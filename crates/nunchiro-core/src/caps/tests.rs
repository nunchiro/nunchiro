//! ORCH-2 O2-03, pure parts: K3 (the meet), step 5 (bypass), step 6 (step-down), in-session mode changes and K7 (depth).
//! Files, settings and the ledger: `tests_io.rs`.
use super::*;
use crate::agent_permission::{ALLOW_SKIP, CODEX_BYPASS, START_IN_SKIP};
use crate::api::PermissionChoice::*;
use crate::ledger::Place;
use serde_json::json;

pub(super) const ALL: [PermissionChoice; 5] = [Own, Ask, AcceptEdits, Auto, FullAccess];
pub(super) const SEATS: [&str; 5] = ["ask", "edits", "auto", "full-access", ""];

pub(super) fn place(seats: &str) -> Place {
    Place {
        seats: seats.into(),
        ..Place::default()
    }
}
fn parent(permission: PermissionChoice) -> Caps {
    Caps {
        permission,
        ..Caps::owner()
    }
}
fn ask(permission: Option<PermissionChoice>) -> CapsAsk {
    CapsAsk {
        permission,
        ..CapsAsk::new(AgentKind::Claude)
    }
}
pub(super) fn s(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

#[test]
fn rank_orders_the_resolved_choices_and_own_has_none() {
    assert_eq!(rank(Own), None);
    assert_eq!(
        [Ask, AcceptEdits, Auto, FullAccess].map(rank),
        [Some(0), Some(1), Some(2), Some(3)]
    );
    // Step 1: Own is the agent's own value; unread (or itself Own) fails closed to Ask.
    assert_eq!(resolve(Own, Some(AcceptEdits)), AcceptEdits);
    assert_eq!(resolve(Own, None), Ask);
    assert_eq!(resolve(Own, Some(Own)), Ask);
    assert_eq!(resolve(Auto, None), Auto);
    // Step 2: an unknown place value fails closed; a new place starts at `auto` (Phase 3, O2-11).
    assert_eq!(
        ["ask", "edits", "auto", "full-access", "AUTO", ""].map(ceiling),
        [Ask, AcceptEdits, Auto, Ask, Ask, Ask]
    );
    assert_eq!(ceiling(&Place::default().seats), Auto);
    assert_eq!(
        ALL.map(name),
        ["own", "ask", "accept-edits", "auto", "full-access"]
    );
}

/// K3 over every parent, place and request: the child never exceeds its parent or its place; an omitted request
/// inherits the meet; an explicit one above it is refused, never narrowed in silence.
#[test]
fn the_child_is_the_meet_and_an_escalation_is_refused() {
    let r = |p| rank(resolve(p, None)).unwrap();
    for p in ALL {
        for seats in SEATS {
            let cap = r(p).min(r(ceiling(seats)));
            let got = clamp(&parent(p), &place(seats), &Limits::default(), &ask(None)).unwrap();
            assert_eq!(r(got.permission), cap, "{p:?} {seats}: inherits the meet");
            assert_ne!(got.permission, Own);
            for q in ALL {
                match clamp(&parent(p), &place(seats), &Limits::default(), &ask(Some(q))) {
                    Ok(c) => {
                        assert!(
                            r(q) <= cap,
                            "{p:?} {seats} {q:?}: granted above the ceiling"
                        );
                        assert_eq!(r(c.permission), r(q), "{p:?} {seats} {q:?}");
                    }
                    Err(e) => {
                        assert!(r(q) > cap, "{p:?} {seats} {q:?}: refused at or below: {e}");
                        assert_eq!(e.code(), "caps_escalation_denied");
                    }
                }
            }
        }
    }
    // The refusal names the ceiling and the command that would start it.
    let refused = |seats, q| {
        clamp(
            &Caps::owner(),
            &place(seats),
            &Limits::default(),
            &ask(Some(q)),
        )
        .unwrap_err()
        .to_string()
    };
    assert_eq!(
        refused("edits", Auto),
        "caps_escalation_denied: your ceiling is accept-edits; start it with --permission accept-edits"
    );
    assert_eq!(
        refused("auto", FullAccess),
        "caps_escalation_denied: your ceiling is auto; start it with --permission auto"
    );
    // `auto` caps a full-access parent at Auto and inherits a narrower parent's choice.
    let auto = |p| clamp(&parent(p), &place("auto"), &Limits::default(), &ask(None));
    assert_eq!(auto(FullAccess).unwrap().permission, Auto);
    assert_eq!(auto(AcceptEdits).unwrap().permission, AcceptEdits);
    assert_eq!(auto(Own).unwrap().permission, Ask, "an unread Own parent");
    let e = clamp(
        &parent(Own),
        &place("auto"),
        &Limits::default(),
        &ask(Some(AcceptEdits)),
    );
    assert!(e.unwrap_err().to_string().contains("your ceiling is ask"));
    // The parent's and the request's Own resolve from what the core read of their configuration.
    let read = CapsAsk {
        parent_own: Some(AcceptEdits),
        own: Some(FullAccess),
        ..ask(None)
    };
    let got = clamp(&parent(Own), &place("auto"), &Limits::default(), &read).unwrap();
    assert_eq!(got.permission, AcceptEdits);
    let own = CapsAsk {
        permission: Some(Own),
        ..read
    };
    let e = clamp(&parent(Own), &place("auto"), &Limits::default(), &own).unwrap_err();
    assert_eq!(
        e.code(),
        "caps_escalation_denied",
        "an Own that reads as full access"
    );
}

#[test]
fn write_and_owner_servers_never_widen() {
    let reader = Caps {
        write: false,
        owner_mcp: false,
        ..Caps::owner()
    };
    let limits = Limits::default();
    let child = clamp(&reader, &place("edits"), &limits, &ask(None)).unwrap();
    assert!(!child.write && !child.owner_mcp, "omitted: inherits");
    let wants = |write, owner_mcp| CapsAsk {
        write,
        owner_mcp,
        ..ask(None)
    };
    let e = clamp(&reader, &place("edits"), &limits, &wants(Some(true), None)).unwrap_err();
    assert_eq!(
        e.to_string(),
        "caps_escalation_denied: your ceiling is read-only; start it with --read-only"
    );
    let e = clamp(&reader, &place("edits"), &limits, &wants(None, Some(true))).unwrap_err();
    assert_eq!(e.code(), "caps_escalation_denied");
    // A writer parent may start a reader, and one with the owner's servers a child without them.
    let child = clamp(
        &Caps::owner(),
        &place("ask"),
        &limits,
        &wants(Some(false), Some(false)),
    );
    let child = child.unwrap();
    assert!(!child.write && !child.owner_mcp);
    let child = clamp(&Caps::owner(), &place("auto"), &limits, &ask(None)).unwrap();
    assert_eq!(
        (child.write, child.depth, child.spawn, child.owner_mcp),
        (true, 1, true, true)
    );
}

/// Step 5: every spelling of a bypass a CLI could still read is found, and none of the ordinary flags.
#[test]
fn every_spelling_of_a_bypass_flag_is_found() {
    let found: &[&[&str]] = &[
        &[START_IN_SKIP],
        &[ALLOW_SKIP],
        &[CODEX_BYPASS],
        &["--yolo"],
        &["--full-auto"],
        &["--dangerously-bypass-hook-trust"],
        &["--dangerously-skip-permissions=true"],
        &["  --dangerously-skip-permissions  "],
        &["--model opus --dangerously-skip-permissions"],
        &["--DANGEROUSLY-SKIP-PERMISSIONS"],
        &["\"--allow-dangerously-skip-permissions\""],
        &["--dangerously-skip"],
        &["--allow-danger"],
        &["--permission-mode", "bypassPermissions"],
        &["--permission-mode=bypassPermissions"],
        &[
            "--settings",
            r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#,
        ],
        &["--permission-mode", " BypassPermissions "],
        &["--model", "opus", "--yolo"],
        &["-p", "do it, then run --yolo"],
        &["-a", "never"],
        &["-a=never"],
        &["-anever"],
        &["--ask-for-approval=never"],
        &["--ask-for-approval", "never"],
        &["-s", "danger-full-access"],
        &["-s=danger-full-access"],
        &["-sdanger-full-access"],
        &["--sandbox=danger-full-access"],
        &["-c", "approval_policy=never"],
        &["-c", "approval_policy = \"never\""],
        &["--config", "sandbox_mode=\"danger-full-access\""],
        &["--config=approval_policy=never"],
        &["-capproval_policy=never"],
        &["-c=sandbox_mode=danger-full-access"],
        &["-c", "profiles={fast={approval_policy=\"never\"}}"],
        &["-c", "\"approval\\u005fpolicy\"=never"],
        &["-c", "a.'sandbox_mode'=\"danger-full-access\""],
    ];
    for args in found {
        assert!(names_bypass(&s(args)).is_some(), "{args:?}");
    }
    let ordinary: &[&[&str]] = &[
        &[],
        &["--permission-mode", "acceptEdits"],
        &["--permission-mode", "auto"],
        &["--allowedTools", "Read"],
        &["--add-dir", "/x"],
        &["--approve-for-me"],
        &["-a", "on-request", "-s", "workspace-write"],
        &["-c", "approvals_reviewer=user"],
        &["-c", "model=o3"],
        &["--model", "opus"],
        &["--disallowedTools", "Edit,Write,MultiEdit,NotebookEdit"],
        &["--strict-mcp-config"],
        &["-p", "review the never-used sandbox"],
    ];
    for args in ordinary {
        assert_eq!(names_bypass(&s(args)), None, "{args:?}");
    }
    // The refusal names the spelling the caller used.
    assert_eq!(
        names_bypass(&s(&["-s", "danger-full-access"])).unwrap(),
        "-s danger-full-access"
    );
    assert_eq!(names_bypass(&s(&["--yolo"])).unwrap(), "--yolo");
}

/// Step 5 in `clamp` and in the core's own arguments: below full access a caller's bypass is refused and the core's own
/// is stripped, a flag and its value together; no place reaches full access, so a child never carries one.
#[test]
fn a_bypass_flag_is_refused_below_full_access_and_stripped_from_built_args() {
    for seats in SEATS {
        for flag in [
            START_IN_SKIP,
            "--allow-dangerously-skip-permissions=1",
            CODEX_BYPASS,
            "-anever",
        ] {
            let with = CapsAsk {
                args: s(&[flag]),
                ..ask(None)
            };
            let e = clamp(&Caps::owner(), &place(seats), &Limits::default(), &with).unwrap_err();
            assert_eq!(e.code(), "caps_bypass_denied", "{seats} {flag}");
            assert!(e.to_string().contains("start it without that flag"), "{e}");
        }
    }
    // The stored-choice mapping adds Claude's allow flag at accept-edits and auto: stripped here.
    for p in [Ask, AcceptEdits, Auto] {
        for kind in [
            AgentKind::Claude,
            AgentKind::Codex,
            AgentKind::Acp,
            AgentKind::Shell,
        ] {
            let args = permission_args(kind, p);
            assert_eq!(names_bypass(&args), None, "{kind:?} {p:?}: {args:?}");
        }
    }
    assert_eq!(
        permission_args(AgentKind::Claude, AcceptEdits),
        s(&["--permission-mode", "acceptEdits"])
    );
    assert_eq!(
        permission_args(AgentKind::Claude, Auto),
        s(&["--permission-mode", "auto"])
    );
    assert_eq!(
        permission_args(AgentKind::Codex, Auto),
        s(&["--approve-for-me"])
    );
    assert_eq!(
        permission_args(AgentKind::Claude, FullAccess),
        s(&[START_IN_SKIP])
    );
    let pairs: &[&[&str]] = &[
        &[ALLOW_SKIP],
        &["--permission-mode", "bypassPermissions"],
        &["-a", "never"],
        &["-s", "danger-full-access"],
        &["-c", "approval_policy=never"],
        &["--config", "sandbox_mode=\"danger-full-access\""],
    ];
    for bypass in pairs {
        let mut built = s(&["--model", "sonnet"]);
        built.extend(s(bypass));
        built.extend(s(&["--add-dir", "/tmp/work"]));
        let kept = built.clone();
        strip_bypass(&mut built, FullAccess);
        assert_eq!(built, kept, "kept at full access");
        for p in [Own, Ask, AcceptEdits, Auto] {
            let mut stripped = kept.clone();
            strip_bypass(&mut stripped, p);
            assert_eq!(
                stripped,
                s(&["--model", "sonnet", "--add-dir", "/tmp/work"]),
                "{p:?} {bypass:?}"
            );
        }
    }
    let mut ordinary = s(&[
        "--permission-mode",
        "auto",
        "-a",
        "on-request",
        "-c",
        "model=o3",
    ]);
    strip_bypass(&mut ordinary, Ask);
    assert_eq!(ordinary.len(), 6, "nothing else goes");
}

/// Step 6: a value the agent does not offer steps down to the nearest narrower one, never up.
#[test]
fn an_unoffered_value_steps_down() {
    let at = |kind, seats, claude| {
        let a = CapsAsk {
            claude,
            ..CapsAsk::new(kind)
        };
        clamp(&Caps::owner(), &place(seats), &Limits::default(), &a)
            .unwrap()
            .permission
    };
    let free = ClaudeLimits::default();
    let no_auto = ClaudeLimits {
        auto_disabled: true,
        ..free
    };
    let neither = ClaudeLimits {
        bypass_disabled: true,
        auto_disabled: true,
    };
    assert_eq!(at(AgentKind::Claude, "auto", free), Auto);
    assert_eq!(at(AgentKind::Claude, "auto", no_auto), AcceptEdits);
    assert_eq!(at(AgentKind::Codex, "edits", free), Ask, "no accept-edits");
    assert_eq!(at(AgentKind::Codex, "auto", free), Auto);
    for kind in [AgentKind::Acp, AgentKind::Shell] {
        assert_eq!(at(kind, "auto", free), Ask, "{kind:?}");
        assert_eq!(step_down(kind, FullAccess, free), Ask, "{kind:?}");
    }
    let no_bypass = ClaudeLimits {
        bypass_disabled: true,
        ..free
    };
    assert_eq!(step_down(AgentKind::Claude, FullAccess, no_bypass), Auto);
    assert_eq!(
        step_down(AgentKind::Claude, FullAccess, neither),
        AcceptEdits
    );
    assert_eq!(step_down(AgentKind::Codex, FullAccess, free), FullAccess);
    for kind in [
        AgentKind::Claude,
        AgentKind::Codex,
        AgentKind::Acp,
        AgentKind::Shell,
    ] {
        assert_eq!(
            step_down(kind, Own, free),
            Ask,
            "{kind:?}: Own is never kept"
        );
        for p in ALL {
            assert!(
                rank(step_down(kind, p, neither)) <= rank(resolve(p, None)),
                "{kind:?} {p:?}"
            );
        }
    }
}

/// Step 5 inside a session: a Claude mode switch and an ACP mode option meet the same ceiling.
#[test]
fn a_mode_change_inside_a_session_meets_the_ceiling() {
    let claude = |c, m| check_claude_mode_switch(c, m).map_err(|e| e.to_string());
    assert_eq!(claude(AcceptEdits, "accept edits"), Ok(AcceptEdits));
    assert_eq!(claude(AcceptEdits, "plan"), Ok(Ask));
    assert_eq!(claude(Ask, "manual"), Ok(Ask));
    assert_eq!(claude(FullAccess, "bypass permissions"), Ok(FullAccess));
    assert_eq!(
        claude(AcceptEdits, "auto"),
        Err("caps_escalation_denied: your ceiling is accept-edits; start it with --permission accept-edits".into())
    );
    for (ceiling, mode) in [
        (Auto, "bypass permissions"),
        (Own, "accept edits"),
        (FullAccess, "yolo"),
    ] {
        assert!(claude(ceiling, mode).is_err(), "{ceiling:?} {mode}");
    }
    assert!(is_acp_mode_config_id("mode") && is_acp_mode_config_id(" Permission_Mode "));
    assert!(is_acp_mode_config_id("approval-mode"));
    assert!(!is_acp_mode_config_id("model") && !is_acp_mode_config_id("thought_level"));
    let acp = |c, v| check_acp_mode_option(c, v).ok();
    assert_eq!(acp(Ask, "ask"), Some(Ask));
    assert_eq!(acp(Ask, "Read_Only"), Some(Ask));
    assert_eq!(acp(Auto, "auto"), Some(Auto));
    assert_eq!(acp(Auto, "accept_edits"), Some(AcceptEdits));
    for (ceiling, value) in [
        (Auto, "yolo"),
        (Auto, "unknown-mode"),
        (Ask, "auto"),
        (Own, "accept-edits"),
    ] {
        assert_eq!(acp(ceiling, value), None, "{ceiling:?} {value}");
    }
    assert_eq!(acp(FullAccess, "unknown-mode"), Some(FullAccess));
}

/// K7: one global depth, default 3, read as 3 outside `1..=6`; spawn is off at the limit and a start past it refused.
#[test]
fn the_depth_fence_reads_fails_closed_and_refuses() {
    let read = |v: Option<serde_json::Value>| {
        Limits::from_features(&v.map(|v| (DEPTH_KEY.to_string(), v)).into_iter().collect()).depth
    };
    assert_eq!(read(None), 3);
    for d in 1..=6u8 {
        assert_eq!(read(Some(json!(d))), d);
        assert!(check_depth(&json!(d)).is_ok());
    }
    for bad in [
        json!(0),
        json!(7),
        json!(-1),
        json!(300),
        json!("4"),
        json!(2.5),
        json!(true),
        json!([3]),
    ] {
        assert_eq!(read(Some(bad.clone())), 3, "{bad}");
        assert!(check_depth(&bad).is_err(), "{bad}");
    }
    assert_eq!(read(Some(json!(null))), 3);
    assert!(check_depth(&json!(null)).is_ok(), "null clears it");
    // The owner's root (0) → 1 → 2 → 3: the third can spawn nothing, and a start from it is refused.
    let limits = Limits::default();
    let p = place("edits");
    let mut caps = Caps::owner();
    for depth in 1..=3 {
        caps = clamp(&caps, &p, &limits, &ask(None)).unwrap();
        assert_eq!(caps.depth, depth);
        assert_eq!(caps.spawn, depth < 3, "{depth}");
    }
    let e = clamp(&caps, &p, &limits, &ask(None)).unwrap_err();
    assert_eq!(
        e.to_string(),
        "depth_limit: depth 3 reached (owner limit). Finish this work in this session."
    );
    // Asking to spawn at the limit does not lift it; a hand-built limit out of range reads as 3.
    let spawn = CapsAsk {
        spawn: Some(true),
        ..ask(None)
    };
    assert!(
        !clamp(&Caps::owner(), &p, &Limits { depth: 1 }, &spawn)
            .unwrap()
            .spawn
    );
    for wild in [0, 7, 255] {
        let deep = Caps {
            depth: 3,
            ..Caps::owner()
        };
        let e = clamp(&deep, &p, &Limits { depth: wild }, &ask(None)).unwrap_err();
        assert_eq!(e.code(), "depth_limit", "{wild}");
    }
    // A parent started with spawn off starts nothing, whatever its depth, and the refusal says so.
    let stopped = Caps {
        spawn: false,
        ..Caps::owner()
    };
    let e = clamp(&stopped, &p, &limits, &ask(None)).unwrap_err();
    assert_eq!(
        e.to_string(),
        "caps_escalation_denied: this seat starts no seats. Finish this work in this session."
    );
}

/// The refusal of a start of `kind` in a place of `seats` whose caller passed `args`, if any.
fn refusal(kind: AgentKind, seats: &str, args: &[&str]) -> Option<String> {
    let a = CapsAsk {
        args: s(args),
        ..CapsAsk::new(kind)
    };
    clamp(&Caps::owner(), &place(seats), &Limits::default(), &a)
        .err()
        .map(|e| e.to_string())
}

/// Audit O2-03 HIGH-1: below full access a Claude caller sets its mode no other way: no settings file or inline JSON
/// (escaped or not), no setting sources, no allow list, no prompt tool, no `--bare`, no `dontAsk`, and no
/// `--permission-mode` above the ceiling; Codex's `--approve-for-me` and agent reviewer above it neither.
#[test]
fn a_caller_cannot_widen_the_permission_another_way() {
    let always: &[&[&str]] = &[
        &["--settings", "/tmp/s.json"],
        &[
            "--settings",
            r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#,
        ],
        &["--settings=/tmp/s.json"],
        &["--setting-sources", "user,project"],
        &["--allowedTools", "Bash"],
        &["--allowed-tools=Bash"],
        &["--permission-prompt-tool", "mcp__x__approve"],
        &["--bare"],
        &["--permission-mode", "dontAsk"],
        &["--permission-mode=dont-ask"],
        &["--permission-mode", "superAdmin"],
    ];
    for seats in ["ask", "edits", "auto"] {
        for args in always {
            let e = refusal(AgentKind::Claude, seats, args);
            assert!(
                e.as_deref().is_some_and(|e| e.starts_with("caps_")),
                "{seats} {args:?}: {e:?}"
            );
        }
    }
    let above: &[(AgentKind, &str, &[&str])] = &[
        (AgentKind::Claude, "ask", &["--permission-mode", "auto"]),
        (
            AgentKind::Claude,
            "ask",
            &["--permission-mode", "acceptEdits"],
        ),
        (AgentKind::Claude, "ask", &["--PERMISSION-MODE", "\"auto\""]),
        (AgentKind::Claude, "edits", &["--permission-mode=auto"]),
        (AgentKind::Codex, "ask", &["--approve-for-me"]),
        (AgentKind::Codex, "ask", &["-c", "approvals_reviewer=agent"]),
        (
            AgentKind::Codex,
            "edits",
            &["-c", "approvals_reviewer=\"agent\""],
        ),
    ];
    for (kind, seats, args) in above {
        let e = refusal(*kind, seats, args).unwrap_or_default();
        assert!(
            e.starts_with("caps_escalation_denied"),
            "{kind:?} {seats} {args:?}: {e}"
        );
    }
    assert_eq!(
        refusal(AgentKind::Claude, "ask", &["--permission-mode", "auto"]).unwrap(),
        "caps_escalation_denied: --permission-mode auto sets its own permission and your ceiling is ask; start it without that flag, with --permission ask"
    );
    let within: &[(AgentKind, &str, &[&str])] = &[
        (AgentKind::Claude, "ask", &["--permission-mode", "plan"]),
        (
            AgentKind::Claude,
            "edits",
            &["--permission-mode", "acceptEdits"],
        ),
        (AgentKind::Claude, "auto", &["--permission-mode", "auto"]),
        (
            AgentKind::Claude,
            "ask",
            &["--disallowedTools", "Edit,Write", "--model", "opus"],
        ),
        (AgentKind::Codex, "auto", &["--approve-for-me"]),
        (
            AgentKind::Codex,
            "auto",
            &["-c", "approvals_reviewer=agent"],
        ),
        (
            AgentKind::Codex,
            "ask",
            &["-c", "model=o3", "-C", "/tmp/work"],
        ),
        (AgentKind::Shell, "ask", &["--settings", "x"]),
    ];
    for (kind, seats, args) in within {
        assert_eq!(
            refusal(*kind, seats, args),
            None,
            "{kind:?} {seats} {args:?}"
        );
    }
}

/// Audit O2-03 HIGH-2: below full access a Codex caller picks no profile and names no permission key in a `-c`
/// override; an override whose key does not read as TOML (a `=` inside a quoted key) fails closed. Claude's `-p` is
/// its prompt and stays.
#[test]
fn a_codex_caller_picks_no_profile_and_overrides_no_permission_key() {
    let refused: &[&[&str]] = &[
        &["-p", "open"],
        &["-popen"],
        &["-p=open"],
        &["--profile", "open"],
        &["--profile=open"],
        &["-c", "profiles.\"a=b\".approval_policy=never"],
        &["-c", "profile=open"],
        &["-c", "default_permissions=open"],
        &["-c", "permissions.open.x=1"],
        &["-c", "sandbox_permissions=[\"disk-full-write-access\"]"],
        &["-c", "sandbox_workspace_write.writable_roots=[\"/\"]"],
        &["-c", "approval_policy=on-request"],
        &["--config=sandbox_mode=workspace-write"],
        &["-c", "no-equals-sign"],
    ];
    for seats in ["ask", "auto"] {
        for args in refused {
            let e = refusal(AgentKind::Codex, seats, args).unwrap_or_default();
            assert!(e.starts_with("caps_"), "{seats} {args:?}: {e}");
        }
    }
    assert_eq!(refusal(AgentKind::Claude, "ask", &["-p", "hi"]), None);
    assert_eq!(
        refusal(AgentKind::Claude, "ask", &["-p", "open the profile"]),
        None
    );
    // The split key is a bypass for every agent's built arguments too.
    assert!(names_bypass(&s(&["-c", "profiles.\"a=b\".approval_policy=never"])).is_some());
}

/// Audit O2-03 HIGH-3: `strip_bypass` drops what `names_bypass` finds, in any case and in quotes, a flag with its value
/// together, and nothing after it.
#[test]
fn strip_bypass_drops_a_two_word_bypass_in_any_spelling() {
    let cases: &[(&[&str], &[&str])] = &[
        (&["-a", "\"never\""], &[]),
        (&["-a", "'never'", "--model", "o3"], &["--model", "o3"]),
        (&["--ASK-FOR-APPROVAL", "never"], &[]),
        (&["-C", "approval_policy=never"], &[]),
        (&["-S", "Danger-Full-Access"], &[]),
        (&["--Permission-Mode", "dontAsk"], &[]),
        (
            &[
                "--PERMISSION-MODE",
                "bypassPermissions",
                "--disallowedTools",
                "Edit,Write",
            ],
            &["--disallowedTools", "Edit,Write"],
        ),
        (
            &["-a", "never extra", "--add-dir", "/x"],
            &["--add-dir", "/x"],
        ),
        (&["\"--yolo\"", "--model", "o3"], &["--model", "o3"]),
        (&["-a", "--yolo", "never"], &[]),
        (
            &["--permission-mode", "--yolo", "dontAsk", "--model", "opus"],
            &["--model", "opus"],
        ),
        (
            &["-s", "--yolo", "danger-full-access", "--model", "opus"],
            &["--model", "opus"],
        ),
        (
            &[
                "--permission-mode",
                "--yolo",
                "bypassPermissions",
                "--model",
                "opus",
            ],
            &["--permission-mode", "--model", "opus"],
        ),
    ];
    for (given, want) in cases {
        assert!(names_bypass(&s(given)).is_some(), "{given:?}");
        for p in [Own, Ask, AcceptEdits, Auto] {
            let mut args = s(given);
            strip_bypass(&mut args, p);
            assert_eq!(args, s(want), "{p:?} {given:?}");
            assert_eq!(names_bypass(&args), None, "{p:?} {given:?}: {args:?}");
        }
    }
}

/// Audit O2-03 MEDIUM-6: an ACP mode option is found by its id in camelCase too, and the sandbox and approval policy
/// ids count.
#[test]
fn an_acp_mode_option_id_is_found_in_any_spelling() {
    for id in [
        "permissionMode",
        "approvalMode",
        "runtimeMode",
        "sandboxMode",
        "sandbox",
        "approval_policy",
        "approvalPolicy",
        "Permissions",
        "PERMISSION-MODE",
    ] {
        assert!(is_acp_mode_config_id(id), "{id}");
    }
    for id in ["model", "modelId", "thought_level", "reasoningEffort"] {
        assert!(!is_acp_mode_config_id(id), "{id}");
    }
}

/// Audit O2-03 MEDIUM-7: an in-session mode change of a read-only session is `Ask`, of a child at most its parent's.
#[test]
fn a_session_ceiling_meets_read_only_and_the_parent() {
    assert_eq!(session_ceiling("auto", false, None), Auto);
    assert_eq!(session_ceiling("auto", true, None), Ask);
    assert_eq!(
        session_ceiling("auto", false, Some(AcceptEdits)),
        AcceptEdits
    );
    assert_eq!(
        session_ceiling("edits", false, Some(FullAccess)),
        AcceptEdits
    );
    assert_eq!(session_ceiling("auto", false, Some(Own)), Ask);
    assert_eq!(ran_choice(Some("accept edits")), AcceptEdits);
    assert_eq!(ran_choice(Some("auto")), Auto);
    assert_eq!(ran_choice(Some("bypass permissions")), FullAccess);
    assert_eq!(ran_choice(Some("full-access")), FullAccess);
    for unknown in [None, Some("own"), Some("plan"), Some("something new")] {
        assert_eq!(ran_choice(unknown), Ask, "{unknown:?}");
    }
}

#[test]
fn acp_mode_choice_and_best_value_respect_ceiling() {
    assert_eq!(acp_mode_choice("default"), Some(Ask));
    assert_eq!(acp_mode_choice("auto_edit"), Some(AcceptEdits));
    assert_eq!(acp_mode_choice("auto-edit"), Some(AcceptEdits));
    assert_eq!(acp_mode_choice("auto"), Some(Auto));
    assert_eq!(acp_mode_choice("yolo"), Some(FullAccess));
    assert_eq!(acp_mode_choice("mystery_mode"), None);

    let options = ["default", "auto_edit", "yolo", "mystery_mode"];
    assert_eq!(best_acp_mode_value(Ask, options), Some(("default", Ask)));
    assert_eq!(
        best_acp_mode_value(AcceptEdits, options),
        Some(("auto_edit", AcceptEdits))
    );
    assert_eq!(
        best_acp_mode_value(Auto, options),
        Some(("auto_edit", AcceptEdits))
    );
    assert_eq!(
        best_acp_mode_value(FullAccess, options),
        Some(("yolo", FullAccess))
    );
    assert_eq!(best_acp_mode_value(Own, options), Some(("default", Ask)));
    // Unknown-only options are never auto-selected even at FullAccess.
    assert_eq!(best_acp_mode_value(FullAccess, ["mystery_mode"]), None);

    // Every ran_mode_label round-trips through ran_choice.
    for choice in [Ask, AcceptEdits, Auto, FullAccess] {
        assert_eq!(ran_choice(Some(ran_mode_label(choice))), choice);
    }
    assert_eq!(ran_choice(Some(ran_mode_label(Own))), Ask);
    // K3 non-escalation on auto_edit vs yolo.
    assert_eq!(
        check_acp_mode_option(AcceptEdits, "auto_edit"),
        Ok(AcceptEdits)
    );
    assert!(check_acp_mode_option(AcceptEdits, "yolo").is_err());
    assert!(check_acp_mode_option(Ask, "auto_edit").is_err());
    assert_eq!(check_acp_mode_option(FullAccess, "yolo"), Ok(FullAccess));
}

/// Carbon re-audit HIGH-2: remaining Claude and Codex CLI permission-widening flags are refused below full access.
#[test]
fn remaining_claude_and_codex_widening_flags_are_refused() {
    let claude_refused: &[&[&str]] = &[
        &["--agents", "{}"],
        &["--agent", "custom"],
        &["--plugin-dir", "/tmp/p"],
        &["--plugin-url=https://example.invalid/p.zip"],
        &["--mcp-config", "/tmp/mcp.json"],
        &["--inherit-permission-mode"],
        &["--permission-prompts"],
    ];
    for seats in ["ask", "edits", "auto"] {
        for args in claude_refused {
            let e = refusal(AgentKind::Claude, seats, args).unwrap_or_default();
            assert!(e.starts_with("caps_"), "claude {seats} {args:?}: {e}");
        }
    }
    let codex_refused: &[&[&str]] = &[
        &["-a", "on-request"],
        &["-a=on-request"],
        &["--ask-for-approval", "untrusted"],
        &["-s", "workspace-write"],
        &["-s=read-only"],
        &["--sandbox", "workspace-write"],
        &["--trust"],
        &["--ignore-rules"],
        &["--ignore-user-config"],
    ];
    for seats in ["ask", "auto"] {
        for args in codex_refused {
            let e = refusal(AgentKind::Codex, seats, args).unwrap_or_default();
            assert!(e.starts_with("caps_"), "codex {seats} {args:?}: {e}");
        }
    }
}

/// O2-11 (Phase 3 default flip): a brand-new place defaults to `seats == "auto"` and `profile == None`
/// (`interactive`, so `live_rules` is empty), and K3 clamps a `FullAccess` parent's child to `Auto`
/// (never `FullAccess`) while monotonically stepping down for `AcceptEdits` and `Ask` parents.
#[test]
fn o2_11_new_place_defaults_to_auto_and_interactive_with_k3_clamp() {
    let fresh = Place::default();
    assert_eq!(fresh.seats, "auto");
    assert_eq!(fresh.profile, None);
    assert!(
        crate::policy::live_rules(&fresh).is_empty(),
        "new place must default to interactive (no live policy rules)"
    );
    let limits = Limits::default();
    let from_full = clamp(&parent(FullAccess), &fresh, &limits, &ask(None)).unwrap();
    assert_eq!(from_full.permission, Auto);
    assert_ne!(from_full.permission, FullAccess);
    assert_eq!(
        clamp(&parent(FullAccess), &fresh, &limits, &ask(Some(FullAccess)))
            .unwrap_err()
            .code(),
        "caps_escalation_denied"
    );
    assert_eq!(
        clamp(&parent(AcceptEdits), &fresh, &limits, &ask(None))
            .unwrap()
            .permission,
        AcceptEdits
    );
    assert_eq!(
        clamp(&parent(Ask), &fresh, &limits, &ask(None))
            .unwrap()
            .permission,
        Ask
    );
    assert_eq!(
        clamp(&parent(Own), &fresh, &limits, &ask(None))
            .unwrap()
            .permission,
        Ask
    );
}
