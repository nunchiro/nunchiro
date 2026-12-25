//! How often a stopped command goes back to its agent, and how an ACP agent's command is judged.
use super::*;
use serde_json::json;

/// Only a higher number of the core starts a new count. The same one, a lower one and none do not.
#[test]
fn only_a_higher_turn_starts_a_new_count() {
    let mut returns = Returns::default();
    let mut next = |turn| returns.one_more(turn);
    assert_eq!([0, 0, 0].map(&mut next), [true, true, false]);
    assert_eq!(
        [5, 0, 5, 3, 0].map(&mut next),
        [true, true, false, false, false]
    );
    assert_eq!([6, 6, 6].map(&mut next), [true, true, false]);
}

/// An ACP command and its variables: which are stopped, and which of them are plain.
#[test]
fn an_acp_command_is_judged_alone_and_with_its_variables() {
    let judge = |command: &str, args: &[&str], env: &[(&str, &str)]| {
        let env: Vec<Value> = env
            .iter()
            .map(|(name, value)| json!({"name": name, "value": value}))
            .collect();
        let params = json!({"command": command, "args": args, "env": env});
        acp_kind(&params, false).map(|(_, plain)| plain)
    };
    // The command is the hit: plain or not is its own form, whatever the variables hold.
    assert_eq!(judge("npm", &["publish"], &[]), Some(true));
    assert_eq!(judge("npm", &["publish"], &[("A", "x\ny; z")]), Some(true));
    assert_eq!(judge("sh", &["-c", "true; npm publish"], &[]), Some(false));
    // Only the variables are the hit.
    for value in [
        "npm publish",
        "it's; npm publish",
        "'; echo 'lark npm publish #",
        "'\\''; npm publish",
        "\n<<E\nnpm publish",
    ] {
        let script = ["-c", "eval \"${X#*lark}\""];
        assert_eq!(
            judge("sh", &script, &[("X", value)]),
            Some(false),
            "{value}"
        );
        assert_eq!(judge("true", &[], &[("X", value)]), Some(false), "{value}");
    }
    let two = [("A", "npm"), ("B", "publish")];
    assert_eq!(judge("sh", &["-c", "$A $B"], &two), Some(false));
    // A name that no shell takes.
    for name in ["", "BASH_FUNC_x%%", "A;B", "A=B", "1A", "A B"] {
        assert_eq!(judge("true", &[], &[(name, "wren")]), Some(false), "{name}");
    }
    assert_eq!(judge("true", &[], &[("A", "wren"), ("_b1", "")]), None);
    assert_eq!(judge("cargo", &["build"], &[]), None);
}
