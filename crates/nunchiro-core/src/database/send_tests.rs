use super::*;
use crate::database::{move_home, receive, tests::home};
use std::{cell::Cell, fs};

const NOW: u64 = 1_800_000_000_000;

/// A moved home with one copy, whose setting names the Mac `other`.
fn source() -> (tempfile::TempDir, PathBuf, Store) {
    let (dir, home) = home();
    move_home(&home, "prepare").unwrap();
    move_home(&home, "finish").unwrap();
    let store = nunchiro_store::home::start(&home).unwrap().unwrap();
    store.copy_when_due().unwrap().unwrap();
    set(
        &home,
        r#"{"machines":{"other":{}},"features":{"backup.to":"other"}}"#,
    );
    (dir, home, store)
}
fn set(home: &Path, settings: &str) {
    fs::write(home.join("settings.json"), settings).unwrap();
}
fn own(home: &Path) -> Vec<nunchiro_store::StoreCopy> {
    nunchiro_store::copies(&home.join("nunchiro.db")).unwrap()
}
/// The core of the other Mac, without the link between.
fn to_home(other: &Path) -> impl Fn(&str, Request) -> Response {
    move |to, request| {
        assert_eq!(to, "other");
        let line = serde_json::to_string(&request).unwrap();
        assert!(line.len() < 400 * 1024, "a request holds 512 KiB");
        match serde_json::from_str(&line).unwrap() {
            Request::Machine(MachineReq::StoreCopyPut { source, step }) => {
                receive::step(other, source, step)
            }
            _ => panic!("{line}"),
        }
    }
}

#[test]
fn the_newest_copy_goes_to_the_other_mac_once_a_day() {
    let (_dir, home, store) = source();
    let other = tempfile::tempdir().unwrap();
    let copy = own(&home)[0].clone();
    let go = ready(&home, &store, NOW).unwrap();
    send(&home, go, NOW, to_home(other.path()));

    let id = machines::health::machine_id(&home);
    let kept = other.path().join("nunchiro.db.from").join(&id);
    let there = || nunchiro_store::copies(&kept.join("nunchiro.db")).unwrap();
    assert_eq!(
        fs::read(&there()[0].path).unwrap(),
        fs::read(&copy.path).unwrap()
    );
    assert!(state(&home)[1].contains("last copy checked there"));
    assert!(receive::state(other.path()).unwrap()[0].contains(&id));

    let second = copy
        .path
        .with_file_name(format!("00000002-{}.db.gz", copy.at + 1));
    assert!(
        ready(&home, &store, NOW + 21 * HOUR).is_none(),
        "no newer one"
    );
    fs::copy(&copy.path, second).unwrap();
    assert!(ready(&home, &store, NOW + 19 * HOUR).is_none(), "one a day");
    let go = ready(&home, &store, NOW + 21 * HOUR).unwrap();
    send(&home, go, NOW + 21 * HOUR, to_home(other.path()));
    assert_eq!(there().len(), 2);
}

/// Off until the user names a Mac, and only while that Mac is linked.
#[test]
fn nothing_leaves_without_the_setting_and_the_link() {
    let (_dir, home, store) = source();
    let never = |_: &str, _: Request| -> Response { panic!("something was sent") };
    for off in [
        "{}",
        r#"{"machines":{"other":{}},"features":{"backup.to":null}}"#,
    ] {
        set(&home, off);
        assert!(ready(&home, &store, NOW).is_none(), "{off}");
        assert!(state(&home)[0].starts_with("No copy goes"));
    }
    set(&home, r#"{"features":{"backup.to":"other"}}"#);
    send(&home, ready(&home, &store, NOW).unwrap(), NOW, never);
    assert!(state(&home)[2].contains("not linked any more"));

    set(&home, r#"{"machines":{"other":{}}}"#);
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    for (mac, ok) in [
        ("third", false),
        ("", false),
        ("other", true),
        ("off", true),
    ] {
        let said = core.handle(crate::database::backup_to(mac));
        assert_eq!(said.is_ok(), ok, "{mac}: {said:?}");
    }
}

/// The last good receipt stays, and the next try comes after an hour.
#[test]
fn a_mac_that_is_away_or_older_gets_the_copy_later() {
    let (_dir, home, store) = source();
    let other = tempfile::tempdir().unwrap();
    let asked = Cell::new(0);
    let older = |_: &str, _: Request| -> Response {
        asked.set(asked.get() + 1);
        Err("unknown variant `store_copy_put`, expected one of `remote`".into())
    };
    send(&home, ready(&home, &store, NOW).unwrap(), NOW, older);
    assert_eq!(asked.get(), 1, "the first refusal ends it");
    assert!(state(&home)[2].contains("other runs an older Nunchiro"));
    assert!(ready(&home, &store, NOW + HOUR / 2).is_none());
    let go = ready(&home, &store, NOW + HOUR).unwrap();
    // It goes away in the middle.
    let there = to_home(other.path());
    let breaks = |to: &str, request: Request| match &request {
        Request::Machine(MachineReq::StoreCopyPut {
            step: CopyStep::Finish,
            ..
        }) => Err("no connection".into()),
        _ => there(to, request),
    };
    send(&home, go, NOW + HOUR, breaks);
    assert_eq!(last(&home).sent, 0);
    let go = ready(&home, &store, NOW + 2 * HOUR).unwrap();
    send(&home, go, NOW + 2 * HOUR, &there);
    let good = last(&home);
    assert_eq!((good.sent, good.error.clone()), (NOW + 2 * HOUR, None));

    // Another Mac is named: its time starts anew.
    set(
        &home,
        r#"{"machines":{"new":{}},"features":{"backup.to":"new"}}"#,
    );
    assert!(ready(&home, &store, NOW + 2 * HOUR).is_some());
}

#[test]
fn a_kept_copy_that_went_bad_is_found_within_a_week() {
    let (_dir, home, store) = source();
    let other = tempfile::tempdir().unwrap();
    let go = ready(&home, &store, NOW).unwrap();
    send(&home, go, NOW, to_home(other.path()));
    let said = || receive::state(other.path()).unwrap().join("");
    receive::look_again(other.path(), NOW);
    assert!(said().contains("opened in the check"), "{}", said());
    let id = machines::health::machine_id(&home);
    let db = other
        .path()
        .join("nunchiro.db.from")
        .join(id)
        .join("nunchiro.db");
    fs::write(&nunchiro_store::copies(&db).unwrap()[0].path, "bad").unwrap();
    receive::look_again(other.path(), NOW + 6 * 24 * HOUR);
    assert!(said().contains("opened in the check"));
    receive::look_again(other.path(), NOW + 7 * 24 * HOUR);
    assert!(said().contains("no copy of it opens"), "{}", said());
}
