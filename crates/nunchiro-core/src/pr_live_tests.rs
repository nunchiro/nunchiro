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
