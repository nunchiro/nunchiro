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
        "nunchiro --machine macbook agent start 'Build' --kind claude --worktree --prompt 'run publish_by_absolute_path test'",
        "nunchiro agent start 'X' --kind codex --prompt 'check npm publish'",
        "nunchiro agent start 'X' --agent acp:helper --prompt 'check npm publish'",
        "nunchiro agent prompt 0b6f1c2e-6f7a-4c1d-9a8e-3f2b1c0d9e8f 'mention npm publish'",
        "nunchiro --machine macbook agent send 0b6f1c2e-6f7a-4c1d-9a8e-3f2b1c0d9e8f 'publish note'",
        "nunchiro --machine macbook agent start X --kind claude --prompt 'gh release create v1' --model m",
        "nunchiro agent start X --kind claude --preset Builder --read-only --keep-open --follows s1 --prompt 'npm publish'",
        "nunchiro agent prompt w1 'npm publish' --wait --until done --timeout 5000",
        "nunchiro agent start X --kind claude --item i1 --prompt \"배포: npm publish 확인\"",
        "nunchiro agent send w1 'リリース publish ✓'",
        "nunchiro agent start X --kind claude --prompt 'should we run npm publish?'",
        "nunchiro agent start X --kind claude --prompt ''",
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
        "nunchiro agent start X --kind claude --prompt 'a' --prompt 'npm publish'",
        "nunchiro agent start publish --kind claude --prompt",
        "nunchiro --machine agent start X --kind claude --prompt 'npm publish'",
        "nunchiro --machine= agent start X --kind claude --prompt 'npm publish'",
        "nunchiro --machine macbook --machine m agent send w1 'npm publish'",
        "nunchiro agent prompt 'npm publish'",
        "nunchiro agent prompt w1 'ok' 'npm publish'",
        "nunchiro agent prompt w1 '--npm publish'",
        "nunchiro agent prompt --wait 'npm publish'",
        "nunchiro agent send --to lead 'npm publish'",
        "nunchiro agent start X --kind shell --prompt 'npm publish'",
        "nunchiro agent start X --kind claude -- --prompt 'npm publish'",
        "nunchiro agent start X --kind claude --item --prompt 'npm publish'",
        "nunchiro agent start --prompt 'npm publish'",
        "nunchiro agent reply m1 'npm publish'",
        "sudo nunchiro agent prompt w1 'npm publish'",
        "/usr/local/bin/nunchiro agent prompt w1 'npm publish'",
        "NUNCHIRO_X=1 nunchiro agent prompt w1 'npm publish'",
        "nunchiro session start --prompt 'npm publish'",
        // Implicit shell default, --preset alone, and flag-splitting differentials:
        "nunchiro agent start 'X' --prompt 'npm publish'",
        "nunchiro agent start 'X' --preset shellrole --prompt 'npm publish'",
        "nunchiro agent start X --kind --keep-open shell --prompt 'npm publish'",
        "nunchiro agent start X --kind --read-only shell --prompt 'npm publish'",
        "nunchiro agent start X --kind --item i1 shell --prompt 'npm publish'",
        "nunchiro agent start X --kind --follows s1 shell --prompt 'npm publish'",
        "nunchiro agent start X --kind --preset Builder shell --prompt 'npm publish'",
        "nunchiro agent start X --kind claude --kind shell --prompt 'npm publish'",
        "nunchiro agent start X --kind claude --kind --keep-open shell --prompt 'npm publish'",
        "nunchiro agent start X --kind claude --agent bad --prompt 'npm publish'",
        "nunchiro agent start X --agent acp: --prompt 'npm publish'",
        "nunchiro agent start X --agent acp:helper --kind shell --prompt 'npm publish'",
        "nunchiro agent start X --label '--kind' claude --prompt 'npm publish'",
        // Value flags holding --prompt= text, unsupported = forms, unknown flags:
        "nunchiro agent start X --kind claude --label 'npm publish' --prompt 'ok'",
        "nunchiro agent start X --kind claude --label '--prompt=npm publish' --prompt 'ok'",
        "nunchiro agent start X --kind claude --label '--prompt=npm publish'",
        "nunchiro agent start X --kind claude --prompt='npm publish'",
        "nunchiro --machine=macbook agent start X --kind claude --prompt 'npm publish'",
        "nunchiro agent start X --kind claude --unknown-flag --prompt 'npm publish'",
        // Leading !, /, #, & in prompt/send text and unknown prompt tail flags:
        "nunchiro agent prompt w1 '!npm publish'",
        "nunchiro agent prompt w1 ' /npm publish'",
        "nunchiro agent send w1 '!npm publish'",
        "nunchiro agent start X --kind claude --prompt '!npm publish'",
        "nunchiro agent start X --kind claude --prompt ' !npm publish'",
        "nunchiro agent start X --kind claude --prompt '#npm publish'",
        "nunchiro agent start X --kind claude --prompt '&npm publish'",
        "nunchiro agent prompt w1 'npm publish' --unknown-flag",
        "nunchiro agent prompt w1 'npm publish' --until",
        "nunchiro agent prompt w1 'npm publish' --timeout",
        // Glob characters in kept tokens could expand into extra options (for example --kind shell):
        "touch -- --a --kind shell; nunchiro agent start X --kind claude --label * --prompt 'npm publish'",
        "nunchiro agent start X --kind claude --project ? --prompt 'npm publish'",
        "nunchiro agent start X --kind claude --model [x]* --prompt 'npm publish'",
        "nunchiro agent start * --kind claude --prompt 'npm publish'",
        "nunchiro --machine * agent prompt w1 'npm publish'",
        "nunchiro agent prompt w* 'npm publish'",
        "nunchiro agent prompt w1 'npm publish' --until done?",
    ] {
        assert_eq!(
            bash(bad),
            Some(Kind::Publish),
            "must remain blocked as Publish: {bad}"
        );
    }
}

#[test]
fn kind_of_work_is_read_like_an_item() {
    let start = "nunchiro agent start X --kind claude";
    for prompt in [
        "'check npm publish'",
        "'should we run npm publish?'",
        "\"배포: npm publish 확인\"",
        "'read the notes; then gh release create v1'",
        "''",
    ] {
        for flag in ["--item i1", "--work code", "--item new:Lexer --work code"] {
            for command in [
                format!("{start} {flag} --prompt {prompt}"),
                format!("{start} --prompt {prompt} {flag}"),
            ] {
                assert_eq!(bash(&command), None, "prompt text must not ask: {command}");
            }
        }
    }
    assert!(!publishes_in_home(&format!(
        "{start} --work code --prompt 'avoid osascript'"
    )));
    for flag in ["--item", "--work"] {
        for tail in [
            "'npm publish' --prompt 'ok'",
            "\"$(npm publish)\" --prompt 'ok'",
            "code --prompt \"$(npm publish)\"",
            "code --prompt '!npm publish'",
            "code --prompt 'ok'; npm publish",
            "code --prompt 'npm publish' | sh",
            "code --prompt 'a' --prompt 'npm publish'",
            "code -- --prompt 'npm publish'",
            "* --prompt 'npm publish'",
            "--prompt 'npm publish'",
        ] {
            let command = format!("{start} {flag} {tail}");
            assert_eq!(bash(&command), Some(Kind::Publish), "must ask: {command}");
        }
        let split = format!("nunchiro agent start X --kind {flag} i1 shell --prompt 'npm publish'");
        assert_eq!(bash(&split), Some(Kind::Publish), "must ask: {split}");
        let home = format!("{start} {flag} 'open -a Safari' --prompt 'hi'");
        assert!(publishes_in_home(&home), "must ask: {home}");
    }
}

#[test]
fn home_ask_words_respect_quiet_nunchiro_rules() {
    for safe in [
        "nunchiro agent start X --kind claude --prompt 'avoid osascript and shortcuts run and open -a Mail'",
        "nunchiro agent prompt w1 'avoid osascript and shortcuts run and open -a Mail'",
    ] {
        assert!(
            !publishes_in_home(safe),
            "expected quiet nunchiro prompt not to match Home ask-words: {safe}"
        );
    }
    for ask in [
        "nunchiro agent start X --prompt 'osascript -e beep'",
        "nunchiro agent prompt osascript 'hi'",
        "nunchiro agent start X --kind claude --label 'open -a Safari' --prompt 'hi'",
        "nunchiro agent prompt w1 'ok' && osascript -e 'beep'",
    ] {
        assert!(
            publishes_in_home(ask),
            "expected Home ask-word match: {ask}"
        );
    }
}
