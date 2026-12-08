//! Unit tests for Home-seat shell wrapper detection in `outward::publishes_in_home`.
use super::*;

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
