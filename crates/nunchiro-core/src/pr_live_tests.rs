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

/// One answer of `gh` about pull request 7: its checks (`null`: none) and its newest commit.
fn answer(draft: bool, review: &str, checks: &str, commit: &str) -> String {
    format!(
        r#"{{"data":{{"repository":{{"p7":{{"number":7,"url":"https://github.com/meadow/seeds/pull/7","state":"OPEN","isDraft":{draft},"reviewDecision":{review},"commits":{{"nodes":[{{"commit":{{"oid":"{commit}","statusCheckRollup":{checks}}}}}]}}}}}}}}}}"#
    )
}

/// The board sends the state, the checks and the commit of the last answer with the link of an open task, always all
/// three from the same answer; without an answer it sends none of them, and the ledger stays as it is.
#[test]
fn a_card_has_the_checks_of_its_pull_request_from_the_last_answer() {
    let home = std::env::temp_dir().join(format!("ns-pull-now-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let (bin, place) = (home.join("bin"), home.join("seeds"));
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&place).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger
        .make(&place, None, "Sort the seeds", &[], false, 1)
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.add_link(crate::ledger::Link::Pr {
                repo: "meadow/seeds".into(),
                number: 7,
                seen: crate::ledger::PrSeen::Draft,
                seen_at: 1,
            })
        })
        .unwrap();
    let stored = fs::read(home.join("ledger.json")).unwrap();
    let link = || {
        let request = Request::Board(BoardReq::BoardSnapshot);
        let reply =
            crate::board::rights::serve(&home, &[], crate::board::rights::Writer::Owner, request);
        let reply = serde_json::to_value(reply.unwrap()).unwrap();
        let cards = reply["board"]["cards"].as_array().unwrap();
        let card = cards.iter().find(|c| c["id"] == task.id.as_str()).unwrap();
        card["links"][0].clone()
    };

    let mut before = vec![("PATH".into(), bin.clone().into())];
    std::mem::swap(&mut shared().env, &mut before);
    let pinned = ["https://github.com/meadow/seeds/pull/7".to_string()];
    let mut at = Instant::now();
    let mut look = |text: &str, code: i32| {
        let gh = bin.join(GH);
        fs::write(
            &gh,
            format!("#!/bin/sh\nprintf '%s' '{text}'\nexit {code}\n"),
        )
        .unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
        at += EVERY + BACKOFF;
        let mut p = shared();
        p.sync(true, &pinned);
        p.front(at, true);
        p.tick(at);
        drop(p);
        link()
    };
    let (one, two) = ("a".repeat(40), "b".repeat(40));
    let failing = r#"{"state":"FAILURE"}"#;
    let running = look(&answer(false, "null", r#"{"state":"PENDING"}"#, &one), 0);
    let approved = look(&answer(false, r#""APPROVED""#, failing, &one), 0);
    let draft = look(&answer(true, "null", failing, &one), 0);
    let pushed = look(&answer(false, "null", "null", &two), 0);
    let passed = look(&answer(false, "null", r#"{"state":"SUCCESS"}"#, &two), 0);
    let strange = look(&answer(false, "null", r#"{"state":"SUCCESS"}"#, "<b>"), 0);
    look(&answer(false, "null", failing, &two), 0);
    let refused = look("no answer", 1);
    look(&answer(false, "null", failing, &two), 0);
    shared().sync(false, &[]);
    let off = link();
    std::mem::swap(&mut shared().env, &mut before);
    let after = fs::read(home.join("ledger.json")).unwrap();
    fs::remove_dir_all(&home).unwrap();

    let now = |state: &str, checks: &str, head: &str| serde_json::json!({"state": state, "checks": checks, "head": head});
    assert_eq!(running["now"], now("open", "pending", &one));
    // An approval or a draft does not hide checks that fail.
    assert_eq!(approved["now"], now("open", "fail", &one));
    assert_eq!(draft["now"], now("draft", "fail", &one));
    // A new commit does not keep the checks of the old one.
    assert_eq!(pushed["now"], now("open", "none", &two));
    assert_eq!(passed["now"], now("open", "pass", &two));
    for (why, link) in [("commit", strange), ("refused", refused), ("off", off)] {
        assert_eq!(link["now"], Value::Null, "{why}");
        assert_eq!(link["number"], 7, "{why}");
    }
    assert_eq!(after, stored, "a look writes nothing");
}
