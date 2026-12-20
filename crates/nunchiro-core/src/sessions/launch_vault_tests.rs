use super::*;
use crate::sessions::{launch_plan, settings};

#[test]
fn launch_plan_vault_regression_permission() {
    use crate::api::PermissionChoice;
    let (home, _, task) = launch_plan::tests::fixture("direct-vault");
    let mut s = Sessions::open(&home).unwrap();
    s.settings
        .features
        .insert(crate::caps::ALLOW_FULL_ACCESS_KEY.into(), true.into());
    let mut launch = s.launch(StartSession::empty(AgentKind::Claude, task.place));
    launch.runtime.vaulted = true;
    launch
        .start
        .args
        .push("--dangerously-skip-permissions".into());
    assert!(settings::allow_full_access(&launch.settings, &home));
    assert_eq!(
        launch_plan::permission(&launch, PermissionChoice::FullAccess),
        PermissionChoice::Ask
    );
    assert!(launch.check_start_args().is_err());
}

#[test]
fn vault_guard_claude_modes() {
    let (_, mut launch) = launch_plan::tests::vault_fixture("vault-modes", false);
    launch.start.args.clear();
    launch.start.resume = Some("conversation".into());
    for mode in ["accept edits", "auto"] {
        launch.ran_mode = Some(mode.into());
        launch.apply_permission(Default::default()).unwrap();
        assert_eq!(launch.permission, ["--permission-mode", "manual"]);
        assert_eq!(launch.ran_mode.as_deref(), Some("manual"));
    }
    launch.start.resume = None;
    for mode in ["auto", "acceptEdits", "dontAsk", "manual", "plan"] {
        for args in [
            vec!["--permission-mode".to_string(), mode.to_string()],
            vec![format!("--permission-mode={mode}")],
        ] {
            let safe = matches!(mode, "manual" | "plan");
            launch.start.args = args.clone();
            assert_eq!(launch_plan::verify_scope(&launch).is_ok(), safe);
            launch.start.args.clear();
            launch.approved_args = args;
            assert_eq!(launch_plan::verify_scope(&launch).is_ok(), safe);
            launch.approved_args.clear();
        }
    }
}
