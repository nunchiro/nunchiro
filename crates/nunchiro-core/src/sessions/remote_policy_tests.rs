use std::collections::BTreeMap;
use std::fs;

use crate::api::LifetimePatch;
use crate::sessions::Sessions;

// Carbon R2-M2: a peer's `permission_answers: true` is a Full access right; this Mac's own lock wins.
#[test]
fn remote_policy_answers_off_while_this_macs_allow_full_access_is_off() {
    let home = std::env::temp_dir().join(format!("nunchiro-remote-policy-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let caller = crate::grants::Caller {
        id: "peer-caller".into(),
        project: home.join("proj"),
    };
    core.remote.callers.insert(
        caller.id.clone(),
        crate::machines::Caller {
            id: caller.id.clone(),
            project: caller.project.clone(),
            permission_answers: true,
            after_reading: None,
            access: None,
        },
    );
    let seen = |core: &mut Sessions| {
        core.remote_policy(&caller, |s| {
            Ok(s.settings.agent_answers.get(&caller.project).copied())
        })
        .unwrap()
    };
    assert_eq!(
        seen(&mut core),
        Some(true),
        "unlocked: the peer's yes stands"
    );
    let mut features = BTreeMap::new();
    features.insert(
        crate::caps::ALLOW_FULL_ACCESS_KEY.into(),
        serde_json::Value::Bool(false),
    );
    core.quit_settings(LifetimePatch {
        features: Some(features),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(seen(&mut core), Some(false), "locked: never a remote yes");
    let _ = fs::remove_dir_all(&home);
}
