use super::*;

/// The window is two minutes from the click, and a clock that went back ends it.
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
            item: item.clone(),
            left: FillKind::Code,
            at_ms: at,
        };
        attempts().insert(attempt_key(&home, "s"), attempt);
        let taken = take_attempt(&home, "s", &stamp, &place, FillKind::Code, now);
        assert_eq!(taken.is_some(), holds, "{now}");
        assert!(take_attempt(&home, "s", &stamp, &place, FillKind::Code, at).is_none());
        assert!(take_attempt(&home, "other", &stamp, &place, FillKind::Code, at).is_none());
    }
}
