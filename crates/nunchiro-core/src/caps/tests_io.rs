//! ORCH-2 O2-03 against files: `Own` read from an agent's configuration (step 1), the owner-only depth save (K7), the
//! staffed seat's arguments, `auto` as a place value and `t97` (no name decides read-only).
use super::own::own_from;
use super::tests::{SEATS, s};
use super::*;
use crate::api::{LifetimePatch, NO_MCP_ARG, PermissionChoice::*, Request};
use crate::ledger::{Ledger, Place};
use serde_json::json;
use std::{fs, path::Path};

fn scratch(name: &str) -> std::path::PathBuf {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-caps-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(&home).unwrap();
    fs::canonicalize(home).unwrap()
}
fn write(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}
/// `resolve_own` without the machine's managed layers or the agent's default folder.
fn own(kind: AgentKind, config: Option<&Path>, cwd: Option<&Path>) -> PermissionChoice {
    own_from(kind, &[], config, cwd)
}

/// Step 1 fails closed: nothing read, or a layer there but unreadable, malformed, unknown or redirected, is `Ask`.
#[test]
fn own_reads_as_ask_whenever_the_configuration_is_in_doubt() {
    let dir = scratch("own-doubt");
    let (missing, nowhere) = (dir.join("missing"), dir.join("no-cwd"));
    for kind in [
        AgentKind::Claude,
        AgentKind::Codex,
        AgentKind::Acp,
        AgentKind::Shell,
    ] {
        assert_eq!(own(kind, None, None), Ask, "{kind:?}");
        assert_eq!(own(kind, Some(&missing), Some(&nowhere)), Ask, "{kind:?}");
    }
    let bypass = r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#;
    for (name, text) in [
        ("malformed", "{not-json"),
        (
            "unknown-mode",
            r#"{"permissions":{"defaultMode":"superAdmin"}}"#,
        ),
        ("mode-not-text", r#"{"permissions":{"defaultMode":3}}"#),
        ("permissions-not-object", r#"{"permissions":"all"}"#),
    ] {
        let cfg = dir.join(name);
        write(&cfg.join("settings.json"), text);
        assert_eq!(own(AgentKind::Claude, Some(&cfg), None), Ask, "{name}");
    }
    // A higher layer that cannot be read decides as Ask, never skipped for a lower bypass: a dangling link, a folder,
    // a file over 1 MiB.
    let cfg = dir.join("claude-cfg");
    write(&cfg.join("settings.json"), bypass);
    assert_eq!(
        own(AgentKind::Claude, Some(&cfg), None),
        FullAccess,
        "the lower layer alone"
    );
    let dangling = dir.join("dangling");
    fs::create_dir_all(dangling.join(".claude")).unwrap();
    std::os::unix::fs::symlink(
        dir.join("nonexistent.json"),
        dangling.join(".claude/settings.local.json"),
    )
    .unwrap();
    assert_eq!(
        own(AgentKind::Claude, Some(&cfg), Some(&dangling)),
        Ask,
        "dangling link"
    );
    let folder = dir.join("folder");
    fs::create_dir_all(folder.join(".claude/settings.json")).unwrap();
    assert_eq!(
        own(AgentKind::Claude, Some(&cfg), Some(&folder)),
        Ask,
        "a folder"
    );
    let big = dir.join("big");
    write(
        &big.join(".claude/settings.json"),
        &" ".repeat((1 << 20) + 1),
    );
    assert_eq!(
        own(AgentKind::Claude, Some(&cfg), Some(&big)),
        Ask,
        "over 1 MiB"
    );
    // Codex: malformed, not UTF-8, a non-text key, a profile or a named permission set.
    for (name, text) in [
        ("bad-toml", "approval_policy = [unclosed"),
        (
            "not-text",
            "approval_policy = 1\nsandbox_mode = \"danger-full-access\"",
        ),
        (
            "profile",
            "profile = \"fast\"\napproval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"",
        ),
        (
            "named",
            "default_permissions = \"open\"\napproval_policy = \"never\"",
        ),
    ] {
        let cfg = dir.join(name);
        write(&cfg.join("config.toml"), text);
        assert_eq!(own(AgentKind::Codex, Some(&cfg), None), Ask, "{name}");
    }
    let raw = dir.join("not-utf8");
    fs::create_dir_all(&raw).unwrap();
    fs::write(raw.join("config.toml"), [0xff, 0xfe, b'=']).unwrap();
    assert_eq!(own(AgentKind::Codex, Some(&raw), None), Ask);
}

/// Step 1 when the configuration is read: the highest layer that sets a value decides, as the agent itself reads it.
#[test]
fn own_reads_the_agents_own_layers_in_their_order() {
    let dir = scratch("own-layers");
    let (cfg, cwd) = (dir.join("claude-cfg"), dir.join("claude-cwd"));
    let mode = |m: &str| format!(r#"{{"permissions":{{"defaultMode":"{m}"}}}}"#);
    write(&cfg.join("settings.json"), &mode("bypassPermissions"));
    assert_eq!(own(AgentKind::Claude, Some(&cfg), Some(&cwd)), FullAccess);
    write(&cwd.join(".claude/settings.json"), &mode("auto"));
    assert_eq!(own(AgentKind::Claude, Some(&cfg), Some(&cwd)), Auto);
    write(
        &cwd.join(".claude/settings.local.json"),
        &mode("acceptEdits"),
    );
    assert_eq!(own(AgentKind::Claude, Some(&cfg), Some(&cwd)), AcceptEdits);
    write(&cfg.join("remote-settings.json"), &mode("plan"));
    assert_eq!(own(AgentKind::Claude, Some(&cfg), Some(&cwd)), Ask);
    let managed = dir.join("managed.json");
    write(&managed, &mode("acceptEdits"));
    assert_eq!(
        own_from(AgentKind::Claude, &[managed], Some(&cfg), Some(&cwd)),
        AcceptEdits
    );
    // A layer that sets no mode passes to the next one.
    let quiet = dir.join("quiet");
    write(
        &quiet.join(".claude/settings.json"),
        r#"{"permissions":null,"model":"opus"}"#,
    );
    assert_eq!(
        own(AgentKind::Claude, Some(&cfg.join("x")), Some(&quiet)),
        Ask
    );
    // A followed link counts as the file it names (a dotfiles folder).
    let linked = dir.join("linked");
    fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(cfg.join("settings.json"), linked.join("settings.json")).unwrap();
    assert_eq!(own(AgentKind::Claude, Some(&linked), None), FullAccess);
    // Codex: in a folder the user's file trusts, the project's file before the user's, key by key.
    let (ccfg, ccwd) = (dir.join("codex-cfg"), dir.join("codex-cwd"));
    let project = ccwd.join(".codex/config.toml");
    write(
        &ccfg.join("config.toml"),
        &format!(
            "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n[projects.\"{}\"]\ntrust_level = \"trusted\"\n",
            ccwd.display()
        ),
    );
    assert_eq!(own(AgentKind::Codex, Some(&ccfg), Some(&ccwd)), FullAccess);
    for (text, want) in [
        ("sandbox_mode = \"workspace-write\"\n", Auto),
        ("approval_policy = \"on-request\"\n", Ask),
        (
            "approval_policy = \"on-request\"\napprovals_reviewer = \"agent\"\n",
            Auto,
        ),
        ("approvals_reviewer = \"agent\"\n", FullAccess),
        ("sandbox_mode = \"read-only\"\n", Ask),
    ] {
        write(&project, text);
        assert_eq!(
            own(AgentKind::Codex, Some(&ccfg), Some(&ccwd)),
            want,
            "{text}"
        );
    }
}

/// Step 1 joined to `clamp`: an `Own` request reads as what the agent's file says, and above the ceiling it is refused.
#[test]
fn an_own_request_is_judged_by_what_the_file_says() {
    let dir = scratch("own-clamp");
    write(
        &dir.join("settings.json"),
        r#"{"permissions":{"defaultMode":"acceptEdits"}}"#,
    );
    let at = |file_mode: PermissionChoice, seats: &str| {
        let ask = CapsAsk {
            permission: Some(Own),
            own: Some(file_mode),
            ..CapsAsk::new(AgentKind::Claude)
        };
        clamp(
            &Caps::owner(),
            &super::tests::place(seats),
            &Limits::default(),
            &ask,
        )
    };
    let read = own(AgentKind::Claude, Some(&dir), None);
    assert_eq!(read, AcceptEdits);
    assert_eq!(at(read, "auto").unwrap().permission, AcceptEdits);
    assert_eq!(
        at(read, "ask").unwrap_err().code(),
        "caps_escalation_denied"
    );
    assert_eq!(
        at(own(AgentKind::Acp, Some(&dir), None), "ask")
            .unwrap()
            .permission,
        Ask
    );
}

/// `orch.depth` is written only by the owner's settings save, checked there; a session, its CLI and another Mac are
/// refused.
#[test]
fn only_the_owners_settings_save_writes_the_depth() {
    let home = scratch("depth");
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    let patch = |v| LifetimePatch {
        features: Some([(DEPTH_KEY.to_string(), v)].into()),
        ..Default::default()
    };
    for bad in [json!(9), json!(0), json!("3")] {
        let e = core
            .handle(Request::QuitSettings { patch: patch(bad) })
            .unwrap_err();
        assert!(e.contains("orch.depth"), "{e}");
    }
    let stored = |core: &crate::sessions::Sessions| core.feature::<serde_json::Value>(DEPTH_KEY);
    assert_eq!(stored(&core), None, "nothing written");
    core.handle(Request::QuitSettings {
        patch: patch(json!(5)),
    })
    .unwrap();
    let features = [(DEPTH_KEY.to_string(), stored(&core).unwrap())].into();
    assert_eq!(Limits::from_features(&features).depth, 5);
    let session = crate::grants::Caller {
        id: "a-session".into(),
        project: home.clone(),
    };
    let save = Request::QuitSettings {
        patch: patch(json!(6)),
    };
    assert_eq!(
        core.check_agent(&session, &save),
        Err("operation not granted".into())
    );
    assert!(crate::machines::settings::check_quit_patch(&patch(json!(6))).is_err());
}

/// Seats the core staffs: the old `ask` and `edits` arguments unchanged, `auto` new, never a bypass flag.
#[test]
fn staffed_seat_args_keep_ask_and_edits_and_add_auto() {
    use AgentKind::{Acp, Claude, Codex, Shell};
    let ro = ["--disallowedTools", "Edit,Write,MultiEdit,NotebookEdit"];
    let manual = ["--permission-mode", "manual"];
    let cat = |parts: &[&[&str]]| s(&parts.concat());
    let table: [(AgentKind, bool, &str, bool, Vec<String>); 14] = [
        (
            Claude,
            false,
            "ask",
            false,
            cat(&[&ro, &manual, &[NO_MCP_ARG]]),
        ),
        (
            Claude,
            false,
            "edits",
            false,
            cat(&[&ro, &manual, &[NO_MCP_ARG]]),
        ),
        (
            Claude,
            false,
            "auto",
            false,
            cat(&[&ro, &manual, &[NO_MCP_ARG]]),
        ),
        (Claude, true, "ask", false, cat(&[&manual, &[NO_MCP_ARG]])),
        (
            Claude,
            true,
            "edits",
            false,
            s(&["--permission-mode", "acceptEdits", NO_MCP_ARG]),
        ),
        (
            Claude,
            true,
            "auto",
            false,
            s(&["--permission-mode", "auto", NO_MCP_ARG]),
        ),
        (
            Claude,
            true,
            "nonsense",
            false,
            cat(&[&manual, &[NO_MCP_ARG]]),
        ),
        (Claude, false, "edits", true, s(&ro)),
        (Claude, true, "ask", true, s(&[])),
        (
            Claude,
            true,
            "edits",
            true,
            s(&["--permission-mode", "acceptEdits"]),
        ),
        (Codex, true, "edits", false, s(&[NO_MCP_ARG])),
        (Codex, false, "auto", false, s(&[NO_MCP_ARG])),
        (
            Codex,
            true,
            "auto",
            false,
            s(&["--approve-for-me", NO_MCP_ARG]),
        ),
        (Acp, true, "auto", false, s(&[])),
    ];
    for (kind, writes, seats, home, want) in table {
        let got = crate::ledger::seat_args(kind, writes, seats, home);
        assert_eq!(got, want, "{kind:?} writes={writes} {seats} home={home}");
    }
    for kind in [Claude, Codex, Acp, Shell] {
        for seats in SEATS {
            for (writes, home) in [(true, true), (true, false), (false, true), (false, false)] {
                let got = crate::ledger::seat_args(kind, writes, seats, home);
                assert_eq!(names_bypass(&got), None, "{kind:?} {seats}: {got:?}");
                assert_eq!(
                    launched_read_only(kind, &got),
                    kind == Claude && !writes,
                    "{kind:?} {seats}"
                );
            }
        }
    }
}

/// Decision 1 (Phase 3, O2-11): a new place starts at `auto` and accepts `ask`, `edits`, and `auto` (never `full-access`).
#[test]
fn a_place_takes_auto_and_starts_at_auto() {
    assert_eq!(Place::default().seats, "auto");
    let home = scratch("place");
    let l = Ledger::open(&home);
    let p = home.join("p");
    assert_eq!(l.place(&p).seats, "auto", "an unknown place");
    assert_eq!(
        l.set_place(&p, None, Some("ask"), None).unwrap().seats,
        "ask"
    );
    assert_eq!(
        l.set_place(&p, None, Some("auto"), None).unwrap().seats,
        "auto"
    );
    assert_eq!(
        l.set_place(&p, None, Some("edits"), None).unwrap().seats,
        "edits"
    );
    assert!(l.set_place(&p, None, Some("full-access"), None).is_err());
    assert_eq!(l.place(&p).seats, "edits", "a refusal writes nothing");
    // A seat's shadow capabilities come from its record and its place, never its name.
    let (t, _) = l.make(&p, Some("lead"), "tax", &[], false, 1).unwrap();
    let t = l
        .seat_on(&t.id, "s1", "review-fix", None, 2, &|_| true)
        .unwrap();
    let seat = &t.seats[0];
    assert!(seat.writes);
    let caps = of_seat(seat, &l.place(&p));
    assert_eq!(
        (caps.write, caps.permission, caps.depth),
        (true, AcceptEdits, 1)
    );
    let reader = crate::ledger::Seat {
        writes: false,
        ..seat.clone()
    };
    let caps = of_seat(&reader, &l.place(&p));
    assert_eq!((caps.write, caps.permission), (false, Ask));
}

/// `t97`: a name never decides read-only. "review-fix" started as a writer is one (and meets one writer per task);
/// "rev-1094-r2" and "Reviewer · tax" started read-only are readers; a role of the user's never overrides the launch.
#[test]
fn a_name_never_decides_read_only() {
    let home = scratch("t97");
    let l = Ledger::open(&home);
    let (place, wt) = (home.join("p"), home.join("wt"));
    let t = l.worktree_made(&place, "lead", &wt, "tax", 1).unwrap();
    let live = |_: &str| true;
    let seat = |session, name, read_only| {
        l.seat_as(&t.id, session, name, Some(&wt), 2, &live, read_only, None)
    };
    let fix = seat("w1", "review-fix", false).unwrap();
    let w1 = fix.seats.iter().find(|s| s.session == "w1").unwrap();
    assert!(w1.writes);
    assert_eq!(w1.role, "builder");
    for name in ["review-other", "Reviewer · tax", "reviewer"] {
        assert!(
            seat("w2", name, false).is_err(),
            "{name}: a second writer, whatever its name"
        );
    }
    assert!(
        l.seat(&wt, "w3", "review-tax", 3, &live).is_err(),
        "a hand start"
    );
    for (session, name, role) in [
        ("r1", "rev-1094-r2", "reviewer"),
        ("r2", "Reviewer · tax", "reviewer"),
        ("r3", "Builder · tax", "reviewer"),
    ] {
        let rev = seat(session, name, true).unwrap();
        let r = rev.seats.iter().find(|s| s.session == session).unwrap();
        assert!(!r.writes, "{name}");
        assert_eq!(r.role, role, "{name}");
    }
}

/// Audit O2-03 HIGH-4: as Codex reads them, a project's `.codex/config.toml` layers count only in a folder the user's
/// `config.toml` trusts (the folder or its git root), from the folder up to that root, nearest first. An untrusted
/// repository's own file never decides `Own`.
#[test]
fn codex_own_reads_a_project_layer_only_in_a_trusted_folder() {
    let dir = scratch("own-codex-trust");
    let (cfg, repo) = (dir.join("codex-cfg"), dir.join("repo"));
    let sub = repo.join("sub");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(&sub).unwrap();
    write(
        &repo.join(".codex/config.toml"),
        "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n",
    );
    let trust = |level: &str| {
        format!(
            "[projects.\"{}\"]\ntrust_level = \"{level}\"\n",
            repo.display()
        )
    };
    assert_eq!(
        own(AgentKind::Codex, None, Some(&repo)),
        Ask,
        "no config folder"
    );
    assert_eq!(
        own(AgentKind::Codex, Some(&cfg), Some(&repo)),
        Ask,
        "no config.toml"
    );
    write(&cfg.join("config.toml"), "model = \"o3\"\n");
    assert_eq!(
        own(AgentKind::Codex, Some(&cfg), Some(&repo)),
        Ask,
        "no trust entry"
    );
    write(&cfg.join("config.toml"), &trust("untrusted"));
    assert_eq!(
        own(AgentKind::Codex, Some(&cfg), Some(&repo)),
        Ask,
        "untrusted"
    );
    write(&cfg.join("config.toml"), &trust("maybe"));
    assert_eq!(
        own(AgentKind::Codex, Some(&cfg), Some(&repo)),
        Ask,
        "unknown level"
    );
    write(&cfg.join("config.toml"), &trust("trusted"));
    assert_eq!(
        own(AgentKind::Codex, Some(&cfg), Some(&repo)),
        FullAccess,
        "trusted"
    );
    assert_eq!(
        own(AgentKind::Codex, Some(&cfg), Some(&sub)),
        FullAccess,
        "a subfolder reads its git root's layer"
    );
    write(
        &sub.join(".codex/config.toml"),
        "approval_policy = \"on-request\"\n",
    );
    assert_eq!(
        own(AgentKind::Codex, Some(&cfg), Some(&sub)),
        Ask,
        "the nearest layer wins"
    );
    // A folder above the git root is not read.
    write(
        &dir.join(".codex/config.toml"),
        "approvals_reviewer = \"agent\"\n",
    );
    fs::remove_file(sub.join(".codex/config.toml")).unwrap();
    fs::remove_file(repo.join(".codex/config.toml")).unwrap();
    assert_eq!(
        own(AgentKind::Codex, Some(&cfg), Some(&sub)),
        Ask,
        "above the root"
    );
}

/// Audit O2-03 HIGH-4 + Carbon re-audit: the automatic reviewer is auto only where the sandbox lets the seat write
/// (an unlisted/untrusted folder defaults to read-only), and covers Codex 0.161.0 reviewer spellings too.
#[test]
fn codex_own_agent_reviewer_in_a_read_only_sandbox_is_ask() {
    let dir = scratch("own-codex-ro");
    let (cfg, trusted, unlisted) = (dir.join("cfg"), dir.join("trusted"), dir.join("unlisted"));
    fs::create_dir_all(&trusted).unwrap();
    fs::create_dir_all(&unlisted).unwrap();
    let trusted_canon = fs::canonicalize(&trusted).unwrap();
    let at = |text: &str, cwd: Option<&Path>| {
        write(&cfg.join("config.toml"), text);
        own(AgentKind::Codex, Some(&cfg), cwd)
    };
    for reviewer in ["agent", "auto_review", "guardian_subagent"] {
        assert_eq!(
            at(
                &format!("sandbox_mode = \"read-only\"\napprovals_reviewer = \"{reviewer}\"\n"),
                Some(&trusted)
            ),
            Ask,
            "explicit read-only {reviewer}"
        );
        assert_eq!(
            at(
                &format!(
                    "sandbox_mode = \"workspace-write\"\napprovals_reviewer = \"{reviewer}\"\n"
                ),
                None
            ),
            Auto,
            "explicit workspace-write {reviewer}"
        );
        assert_eq!(
            at(&format!("approvals_reviewer = \"{reviewer}\"\n"), None),
            Ask,
            "no cwd unlisted default read-only {reviewer}"
        );
        assert_eq!(
            at(
                &format!("approvals_reviewer = \"{reviewer}\"\n"),
                Some(&unlisted)
            ),
            Ask,
            "unlisted folder default read-only {reviewer}"
        );
        assert_eq!(
            at(
                &format!(
                    "approvals_reviewer = \"{reviewer}\"\n[projects.\"{}\"]\ntrust_level = \"trusted\"\n",
                    trusted_canon.display()
                ),
                Some(&trusted)
            ),
            Auto,
            "trusted folder default workspace-write {reviewer}"
        );
    }
}

/// Audit O2-03 LOW-1: a mode that any Claude layer turns off (`disableBypassPermissionsMode`, `disableAutoMode`) is
/// not where `Own` starts: `Ask`.
#[test]
fn claude_own_respects_a_layer_that_turns_the_mode_off() {
    let dir = scratch("own-claude-limits");
    let (cfg, cwd) = (dir.join("cfg"), dir.join("cwd"));
    let mode = |m: &str| format!(r#"{{"permissions":{{"defaultMode":"{m}"}}}}"#);
    write(&cfg.join("settings.json"), &mode("bypassPermissions"));
    assert_eq!(own(AgentKind::Claude, Some(&cfg), Some(&cwd)), FullAccess);
    write(
        &cwd.join(".claude/settings.json"),
        r#"{"permissions":{"disableBypassPermissionsMode":"disable"}}"#,
    );
    assert_eq!(
        own(AgentKind::Claude, Some(&cfg), Some(&cwd)),
        Ask,
        "bypass off"
    );
    write(&cfg.join("settings.json"), &mode("auto"));
    assert_eq!(
        own(AgentKind::Claude, Some(&cfg), Some(&cwd)),
        Auto,
        "auto still on"
    );
    let managed = dir.join("managed.json");
    write(&managed, r#"{"disableAutoMode":"disable"}"#);
    assert_eq!(
        own_from(
            AgentKind::Claude,
            std::slice::from_ref(&managed),
            Some(&cfg),
            Some(&cwd)
        ),
        Ask,
        "auto off"
    );
    write(&managed, r#"{"permissions":{"disableAutoMode":"disable"}}"#);
    assert_eq!(
        own_from(AgentKind::Claude, &[managed], Some(&cfg), Some(&cwd)),
        Ask,
        "auto off under permissions"
    );
    write(&cfg.join("settings.json"), &mode("acceptEdits"));
    assert_eq!(own(AgentKind::Claude, Some(&cfg), Some(&cwd)), AcceptEdits);
}
