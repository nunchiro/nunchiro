use super::*;
use std::{fs, os::unix::fs::PermissionsExt};

/// Error texts of the forge tools pass through the same mask: the user part of an address goes, the host and a path stay.
#[test]
fn an_error_text_has_no_user_part_of_an_address() {
    let bin = std::env::temp_dir().join(format!("ns-forge-{}", std::process::id()));
    fs::create_dir_all(&bin).unwrap();
    let password = ["glpat-", &"a1B2".repeat(5)].concat();
    let text =
        format!("https://oauth2:{password}@gitlab.com/acme/app.git from /etc/forge/config.yml");
    let program = bin.join(GLAB);
    fs::write(&program, format!("#!/bin/sh\necho '{text}' >&2\nexit 1\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let env = vec![("PATH".into(), bin.clone().into())];
    let before = std::mem::replace(&mut shared().env, env);
    let error = run_glab(&[], TIMEOUT).unwrap_err();
    shared().env = before;
    fs::remove_dir_all(&bin).unwrap();
    for kept in ["gitlab.com/acme/app.git", "/etc/forge/config.yml"] {
        assert!(error.contains(kept), "{kept}: {error}");
    }
    for gone in [password.as_str(), "oauth2"] {
        assert!(!error.contains(gone), "{gone}: {error}");
    }
}

/// The secret mask reads the whole text first, so it sees a key together with its value.
#[test]
fn a_value_after_a_key_is_masked_whole() {
    let text = masked("login failed: password=left@right for acme/app");
    assert!(!text.contains("left") && !text.contains("right"), "{text}");
    assert!(
        text.starts_with("login failed: password=[redacted"),
        "{text}"
    );
    assert!(text.ends_with(" for acme/app"), "{text}");
}

/// The text is one line before the mask reads it, so a line break between a key and its value changes nothing.
#[test]
fn a_value_on_the_line_after_its_key_is_masked_whole() {
    let texts = ["\n", "\r\n"]
        .map(|line_break| masked(&format!("password{line_break}=left@right for acme/app")));
    let shows_value = texts
        .each_ref()
        .map(|t| t.contains("left") || t.contains("right"));
    assert_eq!(shows_value, [false, false], "{texts:?}");
    for text in &texts {
        for kept in ["password", "[redacted:"] {
            assert!(text.contains(kept), "{kept}: {text}");
        }
        assert!(text.ends_with(" for acme/app"), "{text}");
    }
}

#[test]
fn a_password_with_an_at_sign_goes_with_the_user_part() {
    let text = masked("fatal: https://ada:hun@ter2@github.com/acme/app.git failed");
    assert_eq!(text, "fatal: github.com/acme/app.git failed");
}

/// Wherever the excerpt cuts, no part of the address before its host is in the text.
#[test]
fn a_cut_leaves_no_user_part_of_an_address() {
    let max = crate::logs::EXCERPT_MAX;
    let address = "https://ada:hunter2@github.com/acme/app.git";
    for before in max - address.len()..=max {
        let long = [&"x".repeat(before), " ", address, " ", &"y ".repeat(max)].concat();
        let text = masked(&long);
        assert!(text.ends_with(" [cut]"), "{before}: {text}");
        for gone in ["https:", "ada", "hunter"] {
            assert!(!text.contains(gone), "{before}: {gone}: {text}");
        }
    }
}
