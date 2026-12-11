use super::*;
use std::fs::OpenOptions;

fn home() -> PathBuf {
    let home = std::env::temp_dir().join(format!("nunchiro-recall-{}", store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    fs::canonicalize(home).unwrap()
}
fn user(text: &str, at: &str) -> String {
    serde_json::json!({"type":"user","timestamp":at,"message":{"role":"user","content":text}})
        .to_string()
        + "\n"
}
fn assistant(text: &str, at: &str) -> String {
    serde_json::json!({"type":"assistant","timestamp":at,
        "message":{"role":"assistant","content":[{"type":"text","text":text}]}})
    .to_string()
        + "\n"
}
fn source(home: &Path, id: &str, body: &str) -> Source {
    let path = home.join(format!("{id}-transcript.jsonl"));
    fs::write(&path, body).unwrap();
    Source {
        id: id.into(),
        kind: AgentKind::Claude,
        label: "Acme invoices".into(),
        path,
        seat: false,
    }
}
fn append(s: &Source, body: &str) {
    let mut f = OpenOptions::new().append(true).open(&s.path).unwrap();
    std::io::Write::write_all(&mut f, body.as_bytes()).unwrap();
}

#[test]
fn index_masks_secrets_and_finds_newest_first() {
    let home = home();
    let a = source(
        &home,
        "s1",
        &(user("What format for Acme invoices?", "2026-11-12T14:00:00Z")
            + &assistant(
                "PDF, PO number in the file name. OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234",
                "2026-11-12T14:05:00Z",
            )),
    );
    refresh(&home, &[a], generation(&home), 7).unwrap();
    let stored = fs::read_to_string(home.join(DIR).join("s1.jsonl")).unwrap();
    assert!(!stored.contains("sk-proj-abcdefghijklmnop1234"), "{stored}");
    let (hits, total) = find(&home, "acme").unwrap();
    assert_eq!(total, 1, "only the user's line holds Acme");
    assert_eq!(hits[0].role, "user");
    let (hits, _) = find(&home, "po number").unwrap();
    assert_eq!(hits[0].at, "2026-11-12T14:05:00Z");
    assert!(hits[0].text.contains("[redacted"), "{}", hits[0].text);
    assert_eq!(
        status(&home, true),
        Status {
            on: true,
            conversations: 1,
            bytes: stored.len() as u64,
            updated_ms: 7
        }
    );
}

#[test]
fn refresh_reads_only_what_changed() {
    let home = home();
    let a = source(&home, "s1", &user("first words", "2026-11-01T00:00:00Z"));
    refresh(&home, std::slice::from_ref(&a), generation(&home), 1).unwrap();
    // A transcript that did not change is not read again: the index file is left as it is.
    let file = home.join(DIR).join("s1.jsonl");
    fs::write(&file, "").unwrap();
    refresh(&home, std::slice::from_ref(&a), generation(&home), 2).unwrap();
    assert_eq!(find(&home, "first").unwrap().1, 0);
    let rebuilt = serde_json::to_string(&Line {
        at: "2026-11-01T00:00:00Z".into(),
        role: "user".into(),
        text: "first words".into(),
    })
    .unwrap();
    fs::write(&file, rebuilt + "\n").unwrap();
    // Appended lines are read from where the last refresh stopped; a half-written last line waits.
    append(
        &a,
        &(user("second words", "2026-11-02T00:00:00Z") + "{\"type\":\"us"),
    );
    refresh(&home, std::slice::from_ref(&a), generation(&home), 3).unwrap();
    assert_eq!(find(&home, "words").unwrap().1, 2);
    append(&a, "er\"}\n");
    refresh(&home, std::slice::from_ref(&a), generation(&home), 4).unwrap();
    assert_eq!(find(&home, "words").unwrap().1, 2, "no line twice");
    // A conversation no longer listed leaves the index.
    refresh(&home, &[], generation(&home), 5).unwrap();
    assert!(!file.exists());
    assert_eq!(status(&home, true).conversations, 0);
}

#[test]
fn forget_removes_lines_and_keeps_them_out() {
    let home = home();
    let a = source(
        &home,
        "s1",
        &(user("Dana prefers short mails", "2026-11-01T00:00:00Z")
            + &user("other words", "2026-11-01T00:01:00Z")),
    );
    refresh(&home, std::slice::from_ref(&a), generation(&home), 1).unwrap();
    forget(
        &home,
        std::slice::from_ref(&a),
        true,
        generation(&home),
        "dana PREFERS short mails",
    )
    .unwrap();
    assert_eq!(find(&home, "dana").unwrap().1, 0);
    assert_eq!(find(&home, "other").unwrap().1, 1);
    // A transcript read again from the start (it shrank) keeps the forgotten line out.
    fs::write(
        &a.path,
        user("Dana prefers short mails", "2026-11-01T00:00:00Z"),
    )
    .unwrap();
    refresh(&home, std::slice::from_ref(&a), generation(&home), 2).unwrap();
    assert_eq!(find(&home, "dana").unwrap().1, 0);
    let all = fs::read_to_string(forgotten_file(&home)).unwrap();
    assert!(!all.to_lowercase().contains("dana"), "only hashes are kept");
}

#[test]
fn clear_deletes_the_index() {
    let home = home();
    let a = source(&home, "s1", &user("words", "2026-11-01T00:00:00Z"));
    refresh(&home, &[a], generation(&home), 1).unwrap();
    clear(&home).unwrap();
    assert!(!home.join(DIR).exists());
    assert_eq!(status(&home, false), Status::default());
    clear(&home).unwrap();
}

#[test]
fn forget_catches_up_first_and_matches_any_line_that_holds_the_text() {
    let home = home();
    let a = source(&home, "s1", &user("first words", "2026-11-01T00:00:00Z"));
    refresh(&home, std::slice::from_ref(&a), generation(&home), 1).unwrap();
    // The bot saved the line a moment ago: its conversation's tail is not indexed yet.
    append(
        &a,
        &(assistant(
            "Kept: Dana prefers short mails. Anything else?",
            "2026-11-01T00:01:00Z",
        ) + &user("DANA PREFERS SHORT MAILS, yes", "2026-11-01T00:02:00Z")),
    );
    forget(
        &home,
        std::slice::from_ref(&a),
        true,
        generation(&home),
        "Dana prefers short mails",
    )
    .unwrap();
    assert_eq!(find(&home, "dana").unwrap().1, 0);
    refresh(&home, std::slice::from_ref(&a), generation(&home), 2).unwrap();
    assert_eq!(
        find(&home, "dana").unwrap().1,
        0,
        "the tail stays out after the next refresh"
    );
    assert_eq!(find(&home, "first").unwrap().1, 1);
}

#[test]
fn forgotten_lines_stay_out_after_off_and_on_and_a_forget_while_off_still_counts() {
    let home = home();
    let a = source(
        &home,
        "s1",
        &(user("Dana prefers short mails", "2026-11-01T00:00:00Z")
            + &user("Lunch is at noon", "2026-11-01T00:01:00Z")
            + &user("other words", "2026-11-01T00:02:00Z")),
    );
    refresh(&home, std::slice::from_ref(&a), generation(&home), 1).unwrap();
    forget(
        &home,
        std::slice::from_ref(&a),
        true,
        generation(&home),
        "dana prefers",
    )
    .unwrap();
    // Off deletes the index, not what was forgotten.
    clear(&home).unwrap();
    // A forget while off reads the transcripts themselves.
    forget(
        &home,
        std::slice::from_ref(&a),
        false,
        generation(&home),
        "lunch is at noon",
    )
    .unwrap();
    assert!(
        !home.join(DIR).exists(),
        "a forget while off makes no index"
    );
    refresh(&home, std::slice::from_ref(&a), generation(&home), 2).unwrap();
    assert_eq!(find(&home, "dana").unwrap().1, 0);
    assert_eq!(find(&home, "lunch").unwrap().1, 0);
    assert_eq!(find(&home, "other").unwrap().1, 1);
}

#[test]
fn a_refresh_that_started_before_off_writes_nothing() {
    let home = home();
    let a = source(&home, "s1", &user("words", "2026-11-01T00:00:00Z"));
    let before = generation(&home);
    clear(&home).unwrap();
    assert!(refresh(&home, std::slice::from_ref(&a), before, 1).is_err());
    assert!(!home.join(DIR).exists(), "the folder is not made again");
    refresh(&home, std::slice::from_ref(&a), generation(&home), 2).unwrap();
    assert_eq!(find(&home, "words").unwrap().1, 1);
}

#[test]
fn a_moved_or_rewritten_transcript_is_read_from_the_start() {
    let home = home();
    let mut a = source(&home, "s1", &user("old words", "2026-11-01T00:00:00Z"));
    refresh(&home, std::slice::from_ref(&a), generation(&home), 1).unwrap();
    // Rewritten in place, same length, a later time: read again, not taken as unchanged.
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&a.path, user("new words", "2026-11-01T00:00:00Z")).unwrap();
    refresh(&home, std::slice::from_ref(&a), generation(&home), 2).unwrap();
    assert_eq!(find(&home, "old").unwrap().1, 0);
    assert_eq!(find(&home, "new").unwrap().1, 1);
    // Another file (a longer one) under the same session: read from its start, not the old offset.
    let other = home.join("moved.jsonl");
    fs::write(
        &other,
        user("moved conversation starts here", "2026-11-02T00:00:00Z")
            + &user("and goes on", "2026-11-02T00:01:00Z"),
    )
    .unwrap();
    a.path = other;
    refresh(&home, std::slice::from_ref(&a), generation(&home), 3).unwrap();
    assert_eq!(find(&home, "moved conversation").unwrap().1, 1);
    assert_eq!(find(&home, "new words").unwrap().1, 0);
}

#[test]
fn private_keys_and_more_key_shapes_never_reach_the_index() {
    let home = home();
    let pem = "Here it is:\n-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmU\nQyNTUxOQAAACDsecretbody\n-----END OPENSSH PRIVATE KEY-----\nthat's all";
    let rsa =
        "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEAsecretrsa\n-----END RSA PRIVATE KEY-----";
    let cut = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANcutoff";
    let pgp = "-----BEGIN PGP PRIVATE KEY BLOCK-----\n\nlQOYBGpgpsecretbody\n-----END PGP PRIVATE KEY BLOCK-----\nafter pgp";
    let headless = "pasted from the middle:\nheadlessbodyline1\nheadlessbodyline2\n-----END RSA PRIVATE KEY-----\nafter end";
    // Built at run time: a literal live-looking key in the source trips the host's secret scanning.
    let (sk, rk) = (
        format!("sk_{}_51Habcdefghijklmnopqrstuv", "live"),
        format!("rk_{}_51Habcdefghijklmnopqrstuv", "live"),
    );
    let a = source(
        &home,
        "s1",
        &(user(pem, "2026-11-01T00:00:00Z")
            + &user(rsa, "2026-11-01T00:00:01Z")
            + &user(cut, "2026-11-01T00:00:02Z")
            + &user(&format!("stripe {sk} and {rk}"), "2026-11-01T00:00:03Z")
            + &user(
                "google AIzaSyA1234567890abcdefghijklmnopqrstu",
                "2026-11-01T00:00:04Z",
            )
            + &user(
                "export GITHUB_TOKEN=\n  plainsecretvalue123 done",
                "2026-11-01T00:00:05Z",
            )
            + &user(
                "export GITHUB_TOKEN=\\\n  continuedsecret456 next",
                "2026-11-01T00:00:06Z",
            )
            + &user(pgp, "2026-11-01T00:00:07Z")
            + &user(headless, "2026-11-01T00:00:08Z")),
    );
    refresh(&home, &[a], generation(&home), 1).unwrap();
    let stored = fs::read_to_string(home.join(DIR).join("s1.jsonl")).unwrap();
    for secret in [
        "b3BlbnNzaC1rZXktdjEAAAAABG5vbmU",
        "secretbody",
        "secretrsa",
        "MIIEvQIBADANcutoff",
        sk.as_str(),
        rk.as_str(),
        "AIzaSyA1234567890abcdefghijklmnopqrstu",
        "plainsecretvalue123",
        "continuedsecret456",
        "lQOYBGpgpsecretbody",
        "headlessbodyline1",
        "headlessbodyline2",
    ] {
        assert!(!stored.contains(secret), "{secret}: {stored}");
    }
    assert!(
        [
            "that's all",
            "done",
            "next",
            "after pgp",
            "pasted from the middle",
            "after end"
        ]
        .iter()
        .all(|w| stored.contains(w)),
        "{stored}"
    );
}

#[test]
fn a_forget_whose_hashes_cannot_be_saved_changes_nothing_and_runs_again() {
    let home = home();
    let a = source(
        &home,
        "s1",
        &user("Dana prefers short mails", "2026-11-01T00:00:00Z"),
    );
    refresh(&home, std::slice::from_ref(&a), generation(&home), 1).unwrap();
    // The hash file cannot be written (a folder sits at its name).
    fs::create_dir_all(forgotten_file(&home)).unwrap();
    assert!(
        forget(
            &home,
            std::slice::from_ref(&a),
            true,
            generation(&home),
            "dana"
        )
        .is_err()
    );
    assert_eq!(
        find(&home, "dana").unwrap().1,
        1,
        "no line is pruned before its hash is kept"
    );
    fs::remove_dir(forgotten_file(&home)).unwrap();
    forget(
        &home,
        std::slice::from_ref(&a),
        true,
        generation(&home),
        "dana",
    )
    .unwrap();
    assert_eq!(find(&home, "dana").unwrap().1, 0);
}

#[test]
fn a_forget_whose_catch_up_fails_says_so() {
    let home = home();
    let a = source(&home, "s1", &user("first words", "2026-11-01T00:00:00Z"));
    refresh(&home, std::slice::from_ref(&a), generation(&home), 1).unwrap();
    append(
        &a,
        &user("Dana prefers short mails", "2026-11-01T00:01:00Z"),
    );
    // The index folder is a link now: the catch-up refuses it.
    let real = home.join("real-index");
    fs::rename(home.join(DIR), &real).unwrap();
    std::os::unix::fs::symlink(&real, home.join(DIR)).unwrap();
    assert!(
        forget(
            &home,
            std::slice::from_ref(&a),
            true,
            generation(&home),
            "dana"
        )
        .is_err()
    );
    // Turned off meanwhile is no failure: the transcripts are read instead.
    let before = generation(&home);
    fs::remove_file(home.join(DIR)).unwrap();
    clear(&home).unwrap();
    forget(&home, std::slice::from_ref(&a), true, before, "dana").unwrap();
    refresh(&home, std::slice::from_ref(&a), generation(&home), 2).unwrap();
    assert_eq!(find(&home, "dana").unwrap().1, 0);
    assert_eq!(find(&home, "first").unwrap().1, 1);
}

#[test]
fn a_transcript_rewritten_in_place_and_longer_is_read_from_the_start() {
    let home = home();
    let a = source(&home, "s1", &user("old words", "2026-11-01T00:00:00Z"));
    refresh(&home, std::slice::from_ref(&a), generation(&home), 1).unwrap();
    let ino = fs::metadata(&a.path).unwrap().ino();
    // Same file, new content that is longer: not taken as an append.
    fs::write(
        &a.path,
        user("new start", "2026-11-02T00:00:00Z") + &user("and more", "2026-11-02T00:01:00Z"),
    )
    .unwrap();
    assert_eq!(fs::metadata(&a.path).unwrap().ino(), ino);
    refresh(&home, std::slice::from_ref(&a), generation(&home), 2).unwrap();
    assert_eq!(find(&home, "old").unwrap().1, 0);
    assert_eq!(find(&home, "new start").unwrap().1, 1);
    assert_eq!(find(&home, "and more").unwrap().1, 1);
}

#[test]
fn a_forget_whose_prune_fails_after_its_hashes_are_saved_prunes_on_the_rerun() {
    let home = home();
    let a = source(
        &home,
        "s1",
        &user("Lunch is at noon", "2026-11-01T00:00:00Z"),
    );
    refresh(&home, std::slice::from_ref(&a), generation(&home), 1).unwrap();
    // The index file cannot be replaced (immutable); the hashes are saved before it.
    let file = home.join(DIR).join("s1.jsonl");
    let flag = |f: &str| {
        let ok = std::process::Command::new("chflags")
            .arg(f)
            .arg(&file)
            .status();
        assert!(ok.unwrap().success());
    };
    flag("uchg");
    let failed = forget(
        &home,
        std::slice::from_ref(&a),
        true,
        generation(&home),
        "lunch",
    );
    flag("nouchg");
    assert!(failed.is_err());
    assert!(fs::read_to_string(forgotten_file(&home)).is_ok_and(|f| f.len() > 2));
    // The rerun has no new hash, and still prunes.
    forget(
        &home,
        std::slice::from_ref(&a),
        true,
        generation(&home),
        "lunch",
    )
    .unwrap();
    assert_eq!(find(&home, "lunch").unwrap().1, 0);
}

/// The index's sources carry the seat flag from the session itself, so a confined seat's transcript is read with no
/// link in any part of the path (a source built with the flag off would read through a folder the seat swapped).
#[test]
fn a_seat_session_is_indexed_as_a_seat() {
    let home = home();
    let seat = home.join("codex-seats/seat-1");
    let day = seat.join("sessions/2026/12/10");
    fs::create_dir_all(&day).unwrap();
    let id = "019a0000-0000-7000-8000-00000000000e";
    let first = serde_json::json!({"type": "session_meta", "payload": {"id": id, "cwd": home}});
    fs::write(
        day.join(format!("rollout-x-{id}.jsonl")),
        format!("{first}\n"),
    )
    .unwrap();
    let version = crate::chat::TESTED_VERSIONS
        .iter()
        .find(|(k, _)| *k == AgentKind::Codex)
        .unwrap()
        .1;
    let mut row: crate::api::Session = serde_json::from_value(serde_json::json!({
        "id": "seat-1", "kind": AgentKind::Codex, "project": home, "cwd": home, "label": "Home",
        "state": crate::api::SessionState::Running, "agent_session_id": id, "agent_version": version,
        "untested": false, "pid": null, "home_lock": true,
    }))
    .unwrap();
    row.codex_home = Some(seat);
    let plan = Plan {
        on: true,
        generation: 0,
        rows: vec![row],
    };
    let sources = plan.sources();
    assert_eq!(sources.len(), 1, "the seat's transcript was not found");
    assert!(
        sources[0].seat,
        "a seat's transcript is indexed as the owner's"
    );
    fs::remove_dir_all(&home).unwrap();
}
