//! Unit tests kept out of `outward.rs`: Home-seat shell wrapper detection in `outward::publishes_in_home`, and the
//! prompt text of Nunchiro's own CLI (`quiet_nunchiro`).
use super::*;

fn bash(c: &str) -> Option<Kind> {
    kind("Bash", &serde_json::json!({ "command": c }))
}

#[test]
fn home_ask_words_catch_shell_wrappers_and_preserve_quieted_safe_commands() {
    for wrapped in [
        "! osascript -e 'display dialog \"hi\"'",
        "csh -c 'osascript -e \"beep\"'",
        "perl -e 'system(\"osascript -e beep\")'",
        "script -q /dev/null osascript",
        "noglob shortcuts run X",
    ] {
        assert!(
            publishes_in_home(wrapped),
            "expected Home ask-word match for wrapper shape: {wrapped}"
        );
    }

    for safe in [
        "rg \"osascript\" src/",
        "grep -rn \"shortcuts run\" docs/",
        "git log --grep \"open -a Safari\"",
        "git commit -m \"avoid osascript and shortcuts run and open -a Mail\"",
        "gh pr create --title \"open -a Safari\" --body \"osascript and shortcuts run\"",
        "echo shortcuts; echo run",
        "open README.md",
        "shortcuts list",
    ] {
        assert!(
            !publishes_in_home(safe),
            "expected safe command not to match Home ask-words: {safe}"
        );
    }
}

#[test]
fn nunchiro_prompt_text_is_quiet_but_its_shell_shape_is_not() {
    let long = format!(
        "nunchiro agent prompt w1 '{}'",
        "npm publish ".repeat(20_000)
    );
    for ok in [
        "nunchiro --machine macbook agent start 'Build' --worktree --prompt 'run publish_by_absolute_path test'",
        "nunchiro agent start 'X' --prompt='check npm publish'",
        "nunchiro agent prompt 0b6f1c2e-6f7a-4c1d-9a8e-3f2b1c0d9e8f 'mention npm publish'",
        "nunchiro --machine macbook agent send 0b6f1c2e-6f7a-4c1d-9a8e-3f2b1c0d9e8f 'publish note'",
        "nunchiro --machine=macbook agent start X --kind claude --prompt 'gh release create v1' --model m",
        "nunchiro agent prompt w1 'npm publish' --wait --until done",
        "nunchiro agent start X --item i1 --prompt \"배포: npm publish 확인\"",
        "nunchiro agent send w1 'リリース publish ✓'",
        "nunchiro agent start X --prompt ''",
        &long,
    ] {
        assert_eq!(bash(ok), None, "nunchiro prompt text must not ask: {ok}");
    }
    for bad in [
        "nunchiro agent start 'X' --prompt 'ok'; npm publish",
        "nunchiro agent start 'X' --prompt \"$(npm publish)\"",
        "nunchiro agent start 'X' --prompt 'npm publish' | sh",
        "nunchiro --unknown-flag agent start 'X' --prompt 'npm publish'",
        "nunchiro agent start 'X' --prompt 'ok' && npm publish",
        "nunchiro agent prompt w1 'ok' || npm publish",
        "nunchiro agent prompt w1 \"`npm publish`\"",
        "nunchiro agent start X --prompt 'a' --prompt 'npm publish'",
        "nunchiro agent start publish --prompt",
        "nunchiro --machine agent start X --prompt 'npm publish'",
        "nunchiro --machine= agent start X --prompt 'npm publish'",
        "nunchiro --machine macbook --machine m agent send w1 'npm publish'",
        "nunchiro agent prompt 'npm publish'",
        "nunchiro agent prompt w1 'ok' 'npm publish'",
        "nunchiro agent prompt w1 '--npm publish'",
        "nunchiro agent prompt --wait 'npm publish'",
        "nunchiro agent send --to lead 'npm publish'",
        "nunchiro agent start X --kind shell --prompt 'npm publish'",
        "nunchiro agent start X --kind claude -- --prompt 'npm publish'",
        "nunchiro agent start X --item --prompt 'npm publish'",
        "nunchiro agent start --prompt 'npm publish'",
        "nunchiro agent reply m1 'npm publish'",
        "sudo nunchiro agent prompt w1 'npm publish'",
        "/usr/local/bin/nunchiro agent prompt w1 'npm publish'",
        "NUNCHIRO_X=1 nunchiro agent prompt w1 'npm publish'",
        "nunchiro session start --prompt 'npm publish'",
    ] {
        assert_eq!(
            bash(bad),
            Some(Kind::Publish),
            "must remain blocked as Publish: {bad}"
        );
    }
}
