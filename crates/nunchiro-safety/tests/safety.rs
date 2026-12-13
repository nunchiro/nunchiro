use nunchiro_safety::authorize::{
    AuthRefusal, Authorized, BrowserRole, CallerClass, TokenScope, authorize, check_access,
    local_only, local_only_sentence,
};
use nunchiro_safety::caps::{
    CapsCore, CapsCoreAsk, CapsCoreRefusal, ClaudeLimits, DEPTH_DEFAULT, Limits, ceiling,
    clamp_core, effective_depth_limit, meet, name as permission_name, offers, rank, resolve,
    step_down,
};
use nunchiro_safety::home_lock::{
    Decision, HomeLockFacts, HomeLockRefusal, Mode, args, decide_facts, decide_verdict,
    deny_servers, effective, locked, name as home_mode_name, named, nunchiro_line, reads,
    stage_line,
};
use nunchiro_safety::outward::{
    CALENDAR, Kind, MAIL, OutwardFacts, OutwardRefusal, OutwardSink, OutwardTarget, classify_tool,
    classify_tool_in_home, decide_outward, publishes_in_home,
};
use nunchiro_vocab::{
    AccessRow, AgentAccess, AgentKind, BrowserAccess, HUMAN_ONLY, HomeLockedAccess, OwnerAccess,
    PeerAccess, PermissionChoice, SeatClass, TokenAccess,
};
use std::path::{Path, PathBuf};

#[test]
fn authorize_enforces_human_only_default_deny_and_mints_witness() {
    let authed: Authorized<&str> = authorize("status", HUMAN_ONLY, CallerClass::OwnerWindow)
        .expect("owner window allowed on HUMAN_ONLY");
    assert_eq!(*authed.request(), "status");
    assert_eq!(authed.access(), HUMAN_ONLY);
    assert_eq!(authed.caller(), CallerClass::OwnerWindow);
    assert_eq!(authed.into_request(), "status");

    assert!(authorize("status", HUMAN_ONLY, CallerClass::OwnerSocket).is_ok());
    assert!(authorize("status", HUMAN_ONLY, CallerClass::OwnerApp).is_ok());

    assert_eq!(
        check_access(HUMAN_ONLY, CallerClass::SessionAgent { home_locked: false }),
        Err(AuthRefusal::AgentDenied)
    );
    assert_eq!(
        check_access(HUMAN_ONLY, CallerClass::SessionAgent { home_locked: true }),
        Err(AuthRefusal::AgentDenied)
    );
    assert_eq!(
        check_access(
            HUMAN_ONLY,
            CallerClass::OutsideToken {
                scope: TokenScope::Full
            }
        ),
        Err(AuthRefusal::TokenDenied)
    );
    assert_eq!(
        check_access(
            HUMAN_ONLY,
            CallerClass::PairedBrowser {
                role: BrowserRole::Reply
            }
        ),
        Err(AuthRefusal::BrowserDenied)
    );
    assert_eq!(
        check_access(HUMAN_ONLY, CallerClass::PeerMachine { read_only: false }),
        Err(AuthRefusal::LocalOnly)
    );
}

#[test]
fn authorize_combines_agent_home_lock_token_browser_owner_and_peer_dimensions() {
    let agent_not_locked = AccessRow {
        agent_session: AgentAccess::Allow,
        home_locked: HomeLockedAccess::Deny,
        token_session: TokenAccess::Supervised,
        paired_browser: BrowserAccess::Answer,
        peer_machine: PeerAccess::WritableOnly,
        ..HUMAN_ONLY
    };
    assert!(
        check_access(
            agent_not_locked,
            CallerClass::SessionAgent { home_locked: false }
        )
        .is_ok()
    );
    assert_eq!(
        check_access(
            agent_not_locked,
            CallerClass::SessionAgent { home_locked: true }
        ),
        Err(AuthRefusal::HomeLockedDenied)
    );
    assert_eq!(
        check_access(
            agent_not_locked,
            CallerClass::OutsideToken {
                scope: TokenScope::Read
            }
        ),
        Err(AuthRefusal::TokenDenied)
    );
    assert!(
        check_access(
            agent_not_locked,
            CallerClass::OutsideToken {
                scope: TokenScope::Supervised
            }
        )
        .is_ok()
    );
    assert_eq!(
        check_access(
            agent_not_locked,
            CallerClass::PairedBrowser {
                role: BrowserRole::Watch
            }
        ),
        Err(AuthRefusal::BrowserDenied)
    );
    assert!(
        check_access(
            agent_not_locked,
            CallerClass::PairedBrowser {
                role: BrowserRole::Answer
            }
        )
        .is_ok()
    );
    assert_eq!(
        check_access(
            agent_not_locked,
            CallerClass::PeerMachine { read_only: true }
        ),
        Err(AuthRefusal::PeerReadOnlyDenied)
    );
    assert!(
        check_access(
            agent_not_locked,
            CallerClass::PeerMachine { read_only: false }
        )
        .is_ok()
    );

    // Logical AND for outside tokens: token_session=Read still fails if agent_session=Deny.
    let token_without_agent = AccessRow {
        token_session: TokenAccess::Read,
        agent_session: AgentAccess::Deny,
        ..HUMAN_ONLY
    };
    assert_eq!(
        check_access(
            token_without_agent,
            CallerClass::OutsideToken {
                scope: TokenScope::Full
            }
        ),
        Err(AuthRefusal::AgentDenied)
    );

    // Owner transport restrictions.
    let window_only = AccessRow {
        owner: OwnerAccess::WindowOnly,
        ..HUMAN_ONLY
    };
    assert!(check_access(window_only, CallerClass::OwnerWindow).is_ok());
    assert_eq!(
        check_access(window_only, CallerClass::OwnerSocket),
        Err(AuthRefusal::WindowOnly)
    );

    let app_only = AccessRow {
        owner: OwnerAccess::AppOnly,
        ..HUMAN_ONLY
    };
    assert!(check_access(app_only, CallerClass::OwnerApp).is_ok());
    assert_eq!(
        check_access(app_only, CallerClass::OwnerSocket),
        Err(AuthRefusal::AppOnly)
    );

    let ask_owner = AccessRow {
        agent_session: AgentAccess::AskOwner,
        ..HUMAN_ONLY
    };
    assert_eq!(
        check_access(ask_owner, CallerClass::SessionAgent { home_locked: false }),
        Err(AuthRefusal::AskOwnerRequired)
    );
}

#[test]
fn local_only_classifies_all_seat_classes() {
    for remote_ok in [SeatClass::Worker, SeatClass::OwnerSession] {
        assert!(
            !local_only(remote_ok),
            "{remote_ok:?} should be placeable remotely"
        );
        assert!(!local_only_sentence(remote_ok).is_empty());
    }
    for pinned in [
        SeatClass::HomeBot,
        SeatClass::PrivateBot,
        SeatClass::ChiefOfStaff,
        SeatClass::Lead,
        SeatClass::Hands,
        SeatClass::Pay,
        SeatClass::ProfileBound,
    ] {
        assert!(local_only(pinned), "{pinned:?} must remain local-only");
        assert!(local_only_sentence(pinned).contains("this Mac"));
    }
}

#[test]
fn caps_ceiling_and_clamp_enforce_monotonicity_and_step_down() {
    assert_eq!(rank(PermissionChoice::Own), None);
    assert_eq!(rank(PermissionChoice::Ask), Some(0));
    assert_eq!(rank(PermissionChoice::FullAccess), Some(3));
    assert_eq!(
        permission_name(PermissionChoice::AcceptEdits),
        "accept-edits"
    );
    assert_eq!(
        resolve(PermissionChoice::Own, Some(PermissionChoice::Own)),
        PermissionChoice::Ask
    );
    assert_eq!(
        resolve(PermissionChoice::Own, Some(PermissionChoice::Auto)),
        PermissionChoice::Auto
    );
    assert_eq!(ceiling("edits"), PermissionChoice::AcceptEdits);
    assert_eq!(ceiling("auto"), PermissionChoice::Auto);
    assert_eq!(ceiling("unknown"), PermissionChoice::Ask);
    assert_eq!(
        meet(PermissionChoice::Auto, PermissionChoice::AcceptEdits),
        PermissionChoice::AcceptEdits
    );
    assert_eq!(effective_depth_limit(0), DEPTH_DEFAULT);
    assert_eq!(effective_depth_limit(99), DEPTH_DEFAULT);
    assert_eq!(effective_depth_limit(5), 5);

    // Codex has no AcceptEdits; steps down to Ask.
    assert!(!offers(
        AgentKind::Codex,
        PermissionChoice::AcceptEdits,
        ClaudeLimits::default()
    ));
    assert_eq!(
        step_down(
            AgentKind::Codex,
            PermissionChoice::AcceptEdits,
            ClaudeLimits::default()
        ),
        PermissionChoice::Ask
    );
    // Claude with bypass disabled steps down from FullAccess to Auto.
    assert_eq!(
        step_down(
            AgentKind::Claude,
            PermissionChoice::FullAccess,
            ClaudeLimits {
                bypass_disabled: true,
                auto_disabled: false
            }
        ),
        PermissionChoice::Auto
    );

    let owner = CapsCore::owner();
    let ask = CapsCoreAsk {
        kind: AgentKind::Claude,
        place_seats: "edits",
        write: Some(true),
        permission: Some(PermissionChoice::AcceptEdits),
        spawn: None,
        owner_mcp: Some(false),
        own: None,
        parent_own: None,
        claude: ClaudeLimits::default(),
    };
    let clamped = clamp_core(owner, Limits::default(), ask).unwrap();
    assert_eq!(clamped.depth, 1);
    assert_eq!(clamped.permission, PermissionChoice::AcceptEdits);
    assert!(clamped.write);
    assert!(clamped.spawn);
    assert!(!clamped.owner_mcp);

    // Permission escalation above place ceiling is refused.
    let escalated = CapsCoreAsk {
        permission: Some(PermissionChoice::Auto),
        ..ask
    };
    assert_eq!(
        clamp_core(owner, Limits::default(), escalated),
        Err(CapsCoreRefusal::PermissionEscalation {
            ceiling: PermissionChoice::AcceptEdits
        })
    );

    // Depth fence refuses children at the limit.
    let at_limit = CapsCore {
        depth: DEPTH_DEFAULT,
        ..owner
    };
    assert_eq!(
        clamp_core(at_limit, Limits::default(), ask),
        Err(CapsCoreRefusal::Depth {
            limit: DEPTH_DEFAULT
        })
    );

    // Read-only parent refuses write escalation.
    let reader = CapsCore {
        write: false,
        ..owner
    };
    assert_eq!(
        clamp_core(reader, Limits::default(), ask),
        Err(CapsCoreRefusal::WriteEscalation)
    );

    // Parent without spawn right refuses child.
    let no_spawn = CapsCore {
        spawn: false,
        ..owner
    };
    assert_eq!(
        clamp_core(no_spawn, Limits::default(), ask),
        Err(CapsCoreRefusal::Spawn)
    );
}

#[test]
fn home_lock_pure_decisions_fail_closed_over_facts() {
    assert_eq!(named("full-access"), Mode::Full);
    assert_eq!(named("bogus"), Mode::Ask);
    assert_eq!(home_mode_name(Mode::FullShell), "full-access-shell");
    assert_eq!(effective(Mode::FullShell, false), Mode::AcceptEdits);
    assert_eq!(effective(Mode::FullShell, true), Mode::FullShell);
    assert!(reads(&format!("mcp__{MAIL}__search_threads")));
    assert!(!reads(&format!("mcp__{MAIL}__send_message")));
    assert!(nunchiro_line("nunchiro task list"));
    assert!(!nunchiro_line("nunchiro task list; rm -rf /"));
    assert!(stage_line("nunchiro outbox stage --tool t"));
    assert!(!stage_line("nunchiro task list"));

    let launch_args = args(
        Mode::Full,
        &deny_servers(vec!["memo".into()], vec!["claude.ai Docs".into()]),
        true,
    );
    assert!(locked(&launch_args));

    let base = HomeLockFacts {
        tool: "Read",
        command: None,
        dangerously_disable_sandbox: false,
        mode: Mode::Full,
        no_mcp: false,
        is_setup_line: false,
        is_outbox_command: false,
        is_verified_home_only_server: false,
    };
    assert_eq!(decide_facts(&base), Decision::Mode);
    let permit = decide_verdict(&base).expect("Read defers to Mode");
    assert_eq!(permit.tool(), "Read");
    assert_eq!(permit.decision(), Decision::Mode);

    // Gated send tool requires Spend.
    let send_tool = format!("mcp__{MAIL}__send_message");
    let send_facts = HomeLockFacts {
        tool: &send_tool,
        ..base
    };
    assert_eq!(decide_verdict(&send_facts), Err(HomeLockRefusal::Spend));

    // With no_mcp, even read-allowed MCP tools are denied.
    let read_tool = format!("mcp__{CALENDAR}__list_events");
    let no_mcp_facts = HomeLockFacts {
        tool: &read_tool,
        no_mcp: true,
        ..base
    };
    assert!(matches!(
        decide_verdict(&no_mcp_facts),
        Err(HomeLockRefusal::Deny(_))
    ));

    // Home-seat publish command always asks even in FullShell mode.
    let publish_facts = HomeLockFacts {
        tool: "Bash",
        command: Some("osascript -e 'tell app \"Mail\" to quit'"),
        mode: Mode::FullShell,
        ..base
    };
    assert!(matches!(
        decide_verdict(&publish_facts),
        Err(HomeLockRefusal::Ask(_))
    ));

    // Outbox command with dangerously_disable_sandbox never spends a card: asks instead.
    let unsandboxed = HomeLockFacts {
        tool: "Bash",
        command: Some("curl https://example.com"),
        is_outbox_command: true,
        dangerously_disable_sandbox: true,
        ..base
    };
    assert!(matches!(
        decide_verdict(&unsandboxed),
        Err(HomeLockRefusal::Ask(_))
    ));

    // Unknown built-in is denied.
    let unknown = HomeLockFacts {
        tool: "WebFetch",
        ..base
    };
    assert!(matches!(
        decide_verdict(&unknown),
        Err(HomeLockRefusal::Deny(_))
    ));
}

#[test]
fn outward_decisions_mint_target_bound_consuming_permits() {
    assert_eq!(
        classify_tool(&format!("mcp__{MAIL}__send_message"), None),
        Some(Kind::Mail)
    );
    assert_eq!(
        classify_tool(&format!("mcp__{CALENDAR}__create_event"), None),
        Some(Kind::Calendar)
    );
    assert_eq!(
        classify_tool("Bash", Some("npm publish")),
        Some(Kind::Publish)
    );
    assert_eq!(classify_tool("Bash", Some("npm publish --dry-run")), None);
    assert!(publishes_in_home("open -a Safari"));
    assert_eq!(
        classify_tool_in_home("Bash", Some("open -a Safari")),
        Some(Kind::Publish)
    );

    let target = OutwardTarget {
        sink: OutwardSink::OutboxEmit,
        target_id: "card-42".into(),
        payload_fingerprint: "sha256:abcd".into(),
    };

    // Empty target fails closed.
    let empty_target = OutwardFacts {
        tool: "Bash",
        command: Some("git status"),
        in_home: false,
        target: OutwardTarget {
            target_id: "   ".into(),
            ..target.clone()
        },
        owner_approved_fingerprint: None,
        requires_approval_when_outward: true,
    };
    assert_eq!(
        decide_outward(&empty_target),
        Err(OutwardRefusal::EmptyTarget)
    );

    // Non-outward command mints a permit without owner approval.
    let safe_facts = OutwardFacts {
        tool: "Bash",
        command: Some("git status"),
        in_home: false,
        target: target.clone(),
        owner_approved_fingerprint: None,
        requires_approval_when_outward: true,
    };
    let permit = decide_outward(&safe_facts).expect("safe command permitted");
    assert_eq!(permit.classification(), None);
    assert_eq!(permit.consume(), target);

    // Outward call without owner approval is refused.
    let unapproved = OutwardFacts {
        tool: "Bash",
        command: Some("cargo publish"),
        in_home: false,
        target: target.clone(),
        owner_approved_fingerprint: None,
        requires_approval_when_outward: true,
    };
    assert_eq!(
        decide_outward(&unapproved),
        Err(OutwardRefusal::ApprovalRequired {
            kind: Kind::Publish,
            reason: Kind::Publish.reason(),
        })
    );

    // Mismatched fingerprint is refused.
    let mismatched = OutwardFacts {
        owner_approved_fingerprint: Some("sha256:other"),
        ..unapproved.clone()
    };
    assert_eq!(
        decide_outward(&mismatched),
        Err(OutwardRefusal::TargetMismatch {
            kind: Kind::Publish
        })
    );

    // Exact matching fingerprint mints a target-bound consuming permit.
    let approved = OutwardFacts {
        owner_approved_fingerprint: Some("sha256:abcd"),
        ..unapproved
    };
    let permit = decide_outward(&approved).expect("exact fingerprint permitted");
    assert_eq!(permit.classification(), Some(Kind::Publish));
    assert_eq!(permit.target().target_id, "card-42");
    let consumed = permit.consume();
    assert_eq!(consumed.payload_fingerprint, "sha256:abcd");
}

#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
fn workspace_root() -> PathBuf {
    crate_root()
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

#[test]
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
fn dependency_closure_allows_only_vocab() {
    let manifest = std::fs::read_to_string(crate_root().join("Cargo.toml"))
        .expect("read nunchiro-safety Cargo.toml");

    // Extract [dependencies] section keys and verify ONLY `nunchiro-vocab` is declared.
    let mut section = String::new();
    let mut deps = Vec::new();
    let mut dev_deps = Vec::new();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed.to_string();
            continue;
        }
        if let Some((key, _)) = trimmed.split_once('=') {
            let k = key.trim().to_string();
            if section == "[dependencies]" {
                deps.push(k);
            } else if section == "[dev-dependencies]" {
                dev_deps.push(k);
            }
        }
    }
    assert_eq!(
        deps,
        vec!["nunchiro-vocab"],
        "nunchiro-safety must depend ONLY on nunchiro-vocab"
    );
    assert!(
        dev_deps.is_empty(),
        "nunchiro-safety should not declare dev-dependencies: {dev_deps:?}"
    );
    let manifest_non_comments: String = manifest
        .lines()
        .map(|l| l.split('#').next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in [
        "nunchiro-wire",
        "nunchiro-core",
        "serde_json",
        "tokio",
        "tungstenite",
        "portable-pty",
        "libc",
        "sha2",
        "toml",
        "ignore",
    ] {
        assert!(
            !manifest_non_comments.contains(forbidden),
            "forbidden crate `{forbidden}` found in nunchiro-safety/Cargo.toml"
        );
    }

    // Also verify the resolved Cargo.lock entry for `nunchiro-safety` lists ONLY `nunchiro-vocab`.
    let lock = std::fs::read_to_string(workspace_root().join("Cargo.lock"))
        .expect("read workspace Cargo.lock");
    let block = lock
        .split("[[package]]")
        .find(|pkg| pkg.contains("name = \"nunchiro-safety\""))
        .expect("nunchiro-safety present in Cargo.lock");
    let dep_list = block
        .split("dependencies = [")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .expect("dependencies array in Cargo.lock for nunchiro-safety");
    let lock_deps: Vec<&str> = dep_list
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| l.trim_end_matches(',').trim_matches('"'))
        .collect();
    assert_eq!(
        lock_deps,
        vec!["nunchiro-vocab"],
        "Cargo.lock dependency closure for nunchiro-safety must be solely nunchiro-vocab"
    );
}

#[test]
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
fn purity_proof_bans_unsafe_and_io() {
    let root = crate_root();
    let lib_rs = std::fs::read_to_string(root.join("src/lib.rs")).expect("read src/lib.rs");
    assert!(
        lib_rs.contains("#![forbid(unsafe_code)]"),
        "nunchiro-safety/src/lib.rs must contain #![forbid(unsafe_code)]"
    );

    let clippy_toml = std::fs::read_to_string(root.join("clippy.toml")).expect("read clippy.toml");
    for required_ban in [
        "std::fs::File",
        "std::fs::read",
        "std::fs::write",
        "std::process::Command",
        "std::net::TcpStream",
        "std::net::UdpSocket",
        "std::env::var",
        "std::env::var_os",
        "std::env::vars",
        "std::env::current_dir",
        "std::time::SystemTime::now",
        "std::time::Instant::now",
    ] {
        assert!(
            clippy_toml.contains(required_ban),
            "clippy.toml must ban `{required_ban}`"
        );
    }

    // Walk every production file in crates/nunchiro-safety/src/ and forbid any I/O, clock,
    // unsafe block, or clippy disallowed_* escape hatch.
    let mut stack = vec![root.join("src")];
    let mut checked = 0usize;
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            checked += 1;
            let text = std::fs::read_to_string(&path).expect("read rs source");
            let code_lines: Vec<&str> = text
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            let code = code_lines.join("\n");
            for forbidden in [
                "std::fs",
                "std::process",
                "std::net",
                "std::os::unix::net",
                "std::env::",
                "SystemTime::now",
                "Instant::now",
                "disallowed_methods",
                "disallowed_types",
            ] {
                assert!(
                    !code.contains(forbidden),
                    "forbidden impure reference `{forbidden}` in {}",
                    path.display()
                );
            }
            for line in &code_lines {
                if line.contains("unsafe") {
                    assert!(
                        line.contains("#![forbid(unsafe_code)]"),
                        "unexpected `unsafe` token in {}: {line}",
                        path.display()
                    );
                }
            }
        }
    }
    assert!(
        checked >= 5,
        "expected to audit at least 5 source files in nunchiro-safety/src/, audited {checked}"
    );
}
