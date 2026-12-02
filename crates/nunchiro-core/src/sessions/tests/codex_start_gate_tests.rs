//! The first-delivery gate of a Codex start: the mark of a start whose launch read no config.
use super::*;

/// A restart (a model switch) starts Codex from a launch that was not prepared: `spawn` reads Codex's config itself,
/// with the launch args. The config is an own folder of this test, never the owner's.
#[test]
fn a_codex_launch_that_read_no_config_is_marked_at_spawn() {
    let home = scratch("gate-fallback");
    let mut core = Sessions::open(&home).unwrap();
    fake_agents();
    let codex_home = home.join("codex-home");
    fs::create_dir_all(&codex_home).unwrap();
    let folder = home.canonicalize().unwrap();
    fs::write(
        codex_home.join("config.toml"),
        format!(
            "[projects.{:?}]\ntrust_level = \"trusted\"\n",
            folder.to_str().unwrap()
        ),
    )
    .unwrap();
    crate::agent_permission::CODEX_HOME_IN_TEST.set(Some(codex_home));
    for (args, unlisted) in [(&[][..], false), (&["-C", "/"], true)] {
        let start = StartSession {
            kind: AgentKind::Codex,
            ..claude_start(&home, args)
        };
        let mut launch = core.launch(start).owner_start().prepare().unwrap();
        assert_eq!(launch.codex_listed, Some(!unlisted), "{args:?}: prepared");
        launch.codex_listed = None; // as the restart's launch
        let session = core.start(&launch).unwrap();
        launch.committed = true;
        assert_eq!(
            core.entries[&session.id].observer.unlisted, unlisted,
            "{args:?}: read at spawn"
        );
    }
    crate::agent_permission::CODEX_HOME_IN_TEST.set(None);
    let _ = core.handle(Request::Stop);
    fs::remove_dir_all(home).unwrap();
}
