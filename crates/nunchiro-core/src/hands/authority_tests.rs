//! The sealed Mac app settings: what verifies, what never does, and how the owner gets back.
use super::*;
use crate::hands::step::{LiveElementWitness, TargetAncestor};
use nunchiro_safety::AllowedAppEntry;
use std::collections::BTreeMap;

const NOTES: &str = "com.apple.Notes";
const APPLE: &str = "APPLE";
const PLANNER: &str = "com.example.planner";
const TEAM: &str = "ABCDE12345";

/// A Mac or a build with no keychain for a seal.
const NOWHERE: &[u8] = b"nowhere";
static MEMORY: Mutex<BTreeMap<PathBuf, Kept>> = Mutex::new(BTreeMap::new());
static KEYCHAINS: Mutex<BTreeMap<PathBuf, PathBuf>> = Mutex::new(BTreeMap::new());

fn real(home: &Path) -> PathBuf {
    home.canonicalize().unwrap_or_else(|_| home.to_path_buf())
}

/// A test home's seal lives in memory, unless the test names a keychain it made. `None`: nowhere (`NOWHERE`).
pub(super) fn memory_kept(home: &Path) -> Option<Kept> {
    let all = MEMORY.lock().unwrap();
    let kept = all.get(&real(home)).cloned().unwrap_or(Kept::Absent);
    (kept != Kept::Data(NOWHERE.to_vec())).then_some(kept)
}

pub(super) fn memory_keep(home: &Path, data: &[u8]) -> Result<(), String> {
    let mut all = MEMORY.lock().unwrap();
    if all.get(&real(home)) == Some(&Kept::Data(b"locked".to_vec())) {
        return Err("locked".into());
    }
    all.insert(real(home), Kept::Data(data.to_vec()));
    Ok(())
}

pub(super) fn keychain_of(home: &Path) -> Option<PathBuf> {
    KEYCHAINS.lock().unwrap().get(&real(home)).cloned()
}

/// A core that starts now: it knows only what is on disk and in the Keychain.
fn restart(home: &Path) {
    *slot(home).lock().unwrap() = None;
}

/// From now on this home's seal is kept, or it is kept nowhere. What the Keychain held before is gone either way.
pub(crate) fn keep(home: &Path, kept: bool) {
    let mut all = MEMORY.lock().unwrap();
    match kept {
        true => all.remove(&real(home)),
        false => all.insert(real(home), Kept::Data(NOWHERE.to_vec())),
    };
    drop(all);
    let _ = std::fs::remove_file(file(home));
    restart(home);
}

fn home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-authority-{name}-{}-{}",
        std::process::id(),
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    list(&dir, NOTES, APPLE, 1);
    list(&dir, PLANNER, TEAM, 1);
    dir
}

pub(crate) fn list(home: &Path, bundle: &str, team: &str, at: u64) {
    let entry = AllowedAppEntry {
        bundle_id: bundle.into(),
        team_id: team.into(),
        electron: false,
        allow_browser: false,
    };
    AllowlistStore::with_lock(home, |s| s.allow_named(entry, None, None, false, at)).unwrap();
}

fn app(home: &Path, bundle: &str) -> AllowedAppRecord {
    AllowlistStore::with_lock(home, |s| Ok(s.known(bundle)?.unwrap().clone())).unwrap()
}

pub(crate) fn set(home: &Path, bundle: &str, profile: HandsProfile) {
    let of = app(home, bundle);
    change(home, |d, _| {
        d.setting_mut(&of).profile = profile;
        Ok(())
    })
    .unwrap();
}

pub(crate) fn give(home: &Path, bot: &str, bundle: &str, auto: bool) {
    let of = AppKey::of(&app(home, bundle));
    change(home, |d, _| {
        d.grants.push(BotGrant {
            bot: bot.into(),
            app: of,
            auto,
        });
        Ok(())
    })
    .unwrap();
}

pub(crate) fn profile(home: &Path, bundle: &str) -> HandsProfile {
    read(home).decisions.profile(&app(home, bundle))
}

fn control(label: &str) -> ControlId {
    let live = LiveElementWitness {
        role: "AXButton".into(),
        title: label.into(),
        container_role: "AXWindow".into(),
        ..Default::default()
    };
    ControlId::of(&press(), &live).unwrap()
}

fn press() -> HandVerb {
    HandVerb::Press { index: 1 }
}

fn remember(home: &Path, bundle: &str, label: &str) {
    let of = app(home, bundle);
    change(home, |d, _| {
        d.rules.push(SafeControlRule {
            id: crate::store::new_id()?,
            app: AppKey::of(&of),
            control: control(label),
            added_at_ms: 1,
        });
        Ok(())
    })
    .unwrap();
}

fn file(home: &Path) -> PathBuf {
    home.join(AUTHORITY_FILE)
}

fn needs_confirm(home: &Path) -> Claim {
    let now = read(home);
    assert_eq!(
        now.decisions,
        Decisions::default(),
        "nothing unverified counts"
    );
    match now.standing {
        Standing::Confirm(claim) => claim,
        other => panic!("{other:?}"),
    }
}

#[test]
fn settings_survive_a_restart_and_start_empty() {
    let home = home("keep");
    assert_eq!(read(&home).standing, Standing::Sealed);
    assert!(!file(&home).exists(), "no decision, no file");
    set(&home, NOTES, HandsProfile::TrustedApp);
    give(&home, "nova", NOTES, true);
    remember(&home, NOTES, "New Note");
    restart(&home);
    let now = read(&home);
    let notes = app(&home, NOTES);
    assert_eq!(now.standing, Standing::Sealed);
    assert_eq!(now.decisions.profile(&notes), HandsProfile::TrustedApp);
    assert!(now.decisions.grant("nova", &notes).unwrap().auto);
    assert!(now.decisions.remembers(&notes, &control("New Note")));
    assert!(!now.decisions.remembers(&notes, &control("New Folder")));
    use std::os::unix::fs::MetadataExt;
    assert_eq!(
        std::fs::metadata(file(&home)).unwrap().mode() & 0o777,
        0o600
    );
}

#[test]
fn hand_edited_trusted_profile_reads_as_careful() {
    let home = home("edit");
    set(&home, NOTES, HandsProfile::Smooth);
    let edited = std::fs::read_to_string(file(&home))
        .unwrap()
        .replace("smooth", "trusted_app");
    std::fs::write(file(&home), edited).unwrap();
    assert_eq!(profile(&home, NOTES), HandsProfile::Careful);
    let claim = needs_confirm(&home);
    assert_eq!(claim.decisions.apps[0].profile, HandsProfile::TrustedApp);
    // Nothing is saved over a file the owner has not judged.
    let err = change(&home, |_, _| Ok(())).unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    restart(&home);
    assert_eq!(profile(&home, NOTES), HandsProfile::Careful);
}

#[test]
fn old_revision_is_refused() {
    let home = home("old");
    set(&home, NOTES, HandsProfile::TrustedApp);
    let old = std::fs::read(file(&home)).unwrap();
    set(&home, NOTES, HandsProfile::Careful);
    std::fs::write(file(&home), &old).unwrap();
    needs_confirm(&home);
    restart(&home);
    needs_confirm(&home);
}

#[test]
fn a_file_of_another_home_or_without_its_key_is_refused() {
    let (one, two) = (home("one"), home("two"));
    set(&one, NOTES, HandsProfile::TrustedApp);
    set(&two, NOTES, HandsProfile::Careful);
    std::fs::copy(file(&one), file(&two)).unwrap();
    needs_confirm(&two);
    // The key is gone, or this program may not read it: the running core keeps the one it read at its start.
    for kept in [Kept::Absent, Kept::Refused, Kept::Data(b"{}".to_vec())] {
        MEMORY.lock().unwrap().insert(real(&one), kept);
        assert_eq!(profile(&one, NOTES), HandsProfile::TrustedApp);
        restart(&one);
        needs_confirm(&one);
        confirm(&one, Some(&needs_confirm(&one).digest)).unwrap();
        assert_eq!(profile(&one, NOTES), HandsProfile::TrustedApp);
    }
    // A removed file is no silent reset either.
    std::fs::remove_file(file(&one)).unwrap();
    needs_confirm(&one);
}

#[test]
fn confirm_takes_only_what_the_owner_saw_or_starts_over() {
    let home = home("confirm");
    set(&home, NOTES, HandsProfile::TrustedApp);
    give(&home, "nova", PLANNER, true);
    let edited = std::fs::read_to_string(file(&home)).unwrap();
    std::fs::write(file(&home), edited.replace("nova", "other")).unwrap();
    let seen = needs_confirm(&home).digest;
    std::fs::write(file(&home), edited.replace("nova", "third")).unwrap();
    let err = confirm(&home, Some(&seen)).unwrap_err();
    assert!(err.contains("changed"), "{err}");
    needs_confirm(&home);
    let seen = needs_confirm(&home).digest;
    let old = std::fs::read(file(&home)).unwrap();
    confirm(&home, Some(&seen)).unwrap();
    assert!(
        read(&home)
            .decisions
            .grant("third", &app(&home, PLANNER))
            .is_some()
    );
    // The new key makes every earlier file worthless.
    std::fs::write(file(&home), old).unwrap();
    needs_confirm(&home);
    confirm(&home, None).unwrap();
    let now = read(&home);
    assert_eq!(now.standing, Standing::Sealed);
    assert_eq!(now.decisions.apps.len() + now.decisions.grants.len(), 0);
}

#[test]
fn a_change_the_keychain_refuses_did_not_happen() {
    let home = home("locked");
    set(&home, NOTES, HandsProfile::Smooth);
    let before = std::fs::read(file(&home)).unwrap();
    let locked = Kept::Data(b"locked".to_vec());
    MEMORY.lock().unwrap().insert(real(&home), locked);
    let notes = app(&home, NOTES);
    let err = change(&home, |d, _| {
        d.setting_mut(&notes).profile = HandsProfile::TrustedApp;
        Ok(())
    })
    .unwrap_err();
    assert!(err.contains("not saved"), "{err}");
    assert_eq!(std::fs::read(file(&home)).unwrap(), before);
    assert_eq!(profile(&home, NOTES), HandsProfile::Smooth);
}

#[test]
fn without_a_keychain_every_app_is_careful_and_nothing_is_saved() {
    let home = home("nowhere");
    set(&home, NOTES, HandsProfile::TrustedApp);
    let nowhere = Kept::Data(NOWHERE.to_vec());
    MEMORY.lock().unwrap().insert(real(&home), nowhere);
    restart(&home);
    assert_eq!(read(&home).standing, Standing::Unavailable);
    assert_eq!(profile(&home, NOTES), HandsProfile::Careful);
    // A listed app whose own "off" was never written down (it was allowed with its text on) still starts unticked: a
    // later "off" for it may be in the file that cannot be read. An app that is not on the list still has its card.
    assert!(!app(&home, NOTES).text_off);
    let offers = |app| crate::hands::autonomy::offers_text(&home, app);
    assert!(!offers(NOTES) && offers("com.example.new"));
    assert!(change(&home, |_, _| Ok(())).is_err());
    assert!(confirm(&home, None).is_err());
}

#[test]
fn a_removed_or_resigned_app_loses_its_decisions() {
    let home = home("gone");
    for bundle in [NOTES, PLANNER] {
        set(&home, bundle, HandsProfile::TrustedApp);
        give(&home, "nova", bundle, true);
        remember(&home, bundle, "New Note");
    }
    // Another team signs the app now.
    list(&home, PLANNER, "ZZZZZ99999", 2);
    assert_eq!(profile(&home, PLANNER), HandsProfile::Careful);
    AllowlistStore::with_lock(&home, |s| s.revoke(NOTES, 3)).unwrap();
    sweep(&home).unwrap();
    let left = read(&home).decisions;
    assert_eq!(
        (left.apps.len(), left.grants.len(), left.rules.len()),
        (0, 0, 0)
    );
    // Back on the list, it starts from nothing.
    list(&home, NOTES, APPLE, 4);
    assert_eq!(profile(&home, NOTES), HandsProfile::Careful);
}

#[test]
fn a_gone_bot_loses_its_apps() {
    let home = home("bot");
    give(&home, "nova", NOTES, true);
    give(&home, "other", NOTES, false);
    forget_bot(&home, "nova").unwrap();
    let left = read(&home).decisions.grants;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].bot, "other");
}

#[test]
fn a_control_of_one_row_or_a_value_has_no_lasting_identity() {
    let mut live = LiveElementWitness {
        title: "New Note".into(),
        ..Default::default()
    };
    assert!(ControlId::of(&press(), &live).is_some());
    live.target_ancestors.push(TargetAncestor::default());
    assert!(ControlId::of(&press(), &live).is_none());
}

// In a keychain made for the test (never the owner's): an item another program put there first is never trusted, and
// the owner's confirm replaces it with one only this executable reads.
#[cfg(target_os = "macos")]
#[test]
fn a_planted_keychain_item_is_refused_until_the_owner_confirms() {
    let home = home("planted");
    let kc = home.join("t.keychain-db");
    let security = |args: &[&str]| {
        // HOME here: `security` keeps the keychain search list under HOME, and the owner's must stay as it is.
        let out = std::process::Command::new("/usr/bin/security")
            .args(args)
            .arg(&kc)
            .env("HOME", &home)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    security(&["create-keychain", "-p", "t"]);
    security(&["set-keychain-settings"]);
    KEYCHAINS.lock().unwrap().insert(real(&home), kc.clone());
    set(&home, NOTES, HandsProfile::TrustedApp);
    restart(&home);
    assert_eq!(profile(&home, NOTES), HandsProfile::TrustedApp);

    let account = real(&home).to_string_lossy().into_owned();
    security(&["delete-generic-password", "-a", &account, "-s", SERVICE]);
    let planted = serde_json::to_string(&Seal {
        key: "00".repeat(32),
        revision: 0,
    })
    .unwrap();
    security(&[
        "add-generic-password",
        "-A",
        "-a",
        &account,
        "-s",
        SERVICE,
        "-w",
        &planted,
    ]);
    restart(&home);
    let seen = needs_confirm(&home).digest;
    confirm(&home, Some(&seen)).unwrap();
    restart(&home);
    assert_eq!(profile(&home, NOTES), HandsProfile::TrustedApp);
    let dump = security(&["dump-keychain", "-a"]);
    assert!(dump.contains("applications (1):"), "{dump}");
    assert!(!dump.contains(&planted), "{dump}");
    security(&["delete-keychain"]);
}

/// Another name or wider rights mean that something besides this core can change or read the file.
#[test]
fn a_file_others_can_reach_is_refused_until_the_owner_confirms() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |home: &Path, mode: u32| {
        std::fs::set_permissions(file(home), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    type Spoil<'a> = &'a dyn Fn(&Path);
    let spoils: [(&str, Spoil); 3] = [
        ("hard link", &|h| {
            std::fs::hard_link(file(h), h.join("second-name")).unwrap()
        }),
        ("group may read", &|h| mode(h, 0o640)),
        ("everyone may read", &|h| mode(h, 0o644)),
    ];
    for (what, spoil) in spoils {
        let home = home("reach");
        set(&home, NOTES, HandsProfile::TrustedApp);
        assert_eq!(profile(&home, NOTES), HandsProfile::TrustedApp);
        spoil(&home);
        assert_eq!(profile(&home, NOTES), HandsProfile::Careful, "{what}");
        needs_confirm(&home);
        // Starting over writes a file of its own.
        confirm(&home, None).unwrap();
        assert_eq!(read(&home).standing, Standing::Sealed, "{what}");
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[test]
fn a_home_reached_through_a_link_gives_nothing() {
    let home = home("linked");
    set(&home, NOTES, HandsProfile::TrustedApp);
    let link = home.with_extension("link");
    std::os::unix::fs::symlink(&home, &link).unwrap();
    needs_confirm(&link);
    let _ = std::fs::remove_file(&link);
    let _ = std::fs::remove_dir_all(&home);
}

/// The same word in another window, or inside another group of controls, is another button.
#[test]
fn a_control_is_known_by_its_window_and_its_parent_too() {
    let of = |window: &str, parent: &str| {
        let live = LiveElementWitness {
            role: "AXButton".into(),
            title: "Apply".into(),
            container_role: "AXWindow".into(),
            container_title: window.into(),
            parent_role: parent.into(),
            ..Default::default()
        };
        ControlId::of(&press(), &live).unwrap()
    };
    let known = of("Colors", "AXGroup");
    assert_eq!(known, of("Colors", "AXGroup"));
    assert_ne!(known, of("Erase Disk", "AXGroup"));
    assert_ne!(known, of("Colors", "AXToolbar"));
}

#[test]
fn hands_interrupted_downgrade_never_accepts_old_file() {
    use std::os::unix::fs::PermissionsExt;
    let home = home("interrupted");
    set(&home, NOTES, HandsProfile::TrustedApp);
    let old = std::fs::read(file(&home)).unwrap();
    let notes = app(&home, NOTES);
    // Stop publication at the file write. After a restart only the committed seal and the old file remain.
    let mode = |m| std::fs::set_permissions(&home, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    let result = change(&home, |d, _| {
        d.setting_mut(&notes).profile = HandsProfile::Careful;
        Ok(())
    });
    mode(0o700);
    assert!(result.is_err());
    std::fs::write(file(&home), old).unwrap();
    restart(&home);
    assert_eq!(profile(&home, NOTES), HandsProfile::Careful);
    needs_confirm(&home);
}
