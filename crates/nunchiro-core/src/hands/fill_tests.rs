use super::*;

/// The window is two minutes from the click, and a clock that went back ends it: for the code after a password, and for
/// the click's own fill, however long that waited.
#[test]
fn an_attempt_ends_after_two_minutes() {
    let home = std::env::temp_dir().join("nunchiro-fill-attempt");
    let place = VerifiedPlace {
        app_name: "Chat".into(),
        bundle_id: "com.example.chat".into(),
        team_id: "TEAM".into(),
        signer: None,
        web: None,
    };
    let stamp = steer::stamp(&home, "s");
    let item = VaultItem {
        id: "v".into(),
        label: "Chat".into(),
        app_bundle_id: place.bundle_id.clone(),
        team_id: place.team_id.clone(),
        origin: None,
        has_password: true,
        has_totp: true,
        once: false,
        created_at_ms: 0,
        used_at_ms: None,
    };
    let at = 10_000;
    for (now, holds) in [
        (at, true),
        (at + ATTEMPT_MS - 1, true),
        (at + ATTEMPT_MS, false),
        (at - 1, false),
    ] {
        let attempt = Attempt {
            stamp: stamp.clone(),
            bundle_id: place.bundle_id.clone(),
            click: Click {
                item: item.clone(),
                at_ms: at,
            },
            taken: false,
        };
        attempts().insert(attempt_key(&home, "s"), attempt);
        let taken = take_attempt(&home, "s", &stamp, &place, now);
        assert_eq!(taken.is_some(), holds, "{now}");
        assert!(take_attempt(&home, "s", &stamp, &place, at).is_none());
        assert!(take_attempt(&home, "other", &stamp, &place, at).is_none());
    }
    let now = crate::queue::now_ms();
    for (at_ms, over) in [
        (now - ATTEMPT_MS, true),
        (now - ATTEMPT_MS / 2, false),
        (now + ATTEMPT_MS, true),
    ] {
        let click = Click {
            item: item.clone(),
            at_ms,
        };
        let fill = Fill {
            home: &home,
            session_id: "s",
            bundle: &place.bundle_id,
            snapshot_id: "snap",
            stamp: &stamp,
            click: Some(&click),
            under: &crate::hands::gate::Authority::Owner,
        };
        let told = fill.still_steered().unwrap_err();
        assert_eq!(told.contains("click_expired"), over, "{told}");
    }
}
