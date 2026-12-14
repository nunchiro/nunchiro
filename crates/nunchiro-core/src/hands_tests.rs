use super::*;
use crate::outbox::effect::EffectState;

#[test]
fn ambiguous_shortcut_stderr_with_hash_mismatch_stays_unknown_without_revoking_pin() {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-hands-unit-{}-{}",
        std::process::id(),
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let sha = "e".repeat(64);
    shortcuts::ShortcutStore::with_lock(&dir, |s| s.allow("Deploy", &sha, 1_000)).unwrap();
    let args = json!({"name": "Deploy", "content_sha256": sha});
    let staged = stage_effect_only(&dir, "shortcut_run", &args, 2_000).unwrap();
    approve_and_ready_effect_for_test(&dir, &staged.effect_id, 2_100).unwrap();
    let claim_at = 2_100 + crate::outbox::UNDO_MS + 10;
    EffectStore::with_lock(&dir, |s| {
        s.claim_for_dispatch(&staged.effect_id, &staged.binding_hash, 1, claim_at)
            .map(|_| ())
    })
    .unwrap();
    let err = finish_effect_outcome(
        &dir,
        &staged.effect_id,
        "shortcut_run",
        &args,
        true,
        Err("shortcut_run_ambiguous: failed after start (exit 1): shortcut_hash_mismatch".into()),
        Some(claim_at + 10),
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::EffectBlocked)
    );
    assert!(matches!(
        EffectStore::open(&dir)
            .unwrap()
            .get(&staged.effect_id)
            .map(|r| &r.state),
        Some(EffectState::Unknown { .. })
    ));
    assert!(
        shortcuts::ShortcutStore::with_lock(&dir, |s| s.verify_pinned("Deploy", &sha)).is_ok(),
        "post-start shortcut stderr must not revoke the owner pin"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
