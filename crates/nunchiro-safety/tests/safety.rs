use nunchiro_safety::authorize::{
    AuthRefusal, Authorized, BrowserRole, CallerClass, TokenScope, authorize, check_access,
    local_only, local_only_sentence,
};
use nunchiro_safety::caps::{
    CapsCore, CapsCoreAsk, CapsCoreRefusal, ClaudeLimits, DEPTH_DEFAULT, Limits, ceiling,
    clamp_core, effective_depth_limit, meet, name as permission_name, offers, rank, resolve,
    step_down,
};
use nunchiro_safety::grants::{GrantsRefusal, LaunchGrantsInput, resolve_launch_grants};
use nunchiro_safety::home_lock::{
    Decision, HomeLockFacts, HomeLockRefusal, Mode, args, decide_facts, decide_verdict,
    deny_servers, effective, hands_args, hands_line, locked, name as home_mode_name, named,
    nunchiro_line, reads, skill_get_line, stage_line,
};
use nunchiro_safety::outward::{
    CALENDAR, Kind, MAIL, OutwardApproval, OutwardFacts, OutwardRefusal, OutwardSink,
    OutwardTarget, classify_tool, classify_tool_in_home, decide_outward, publishes_in_home,
};
use nunchiro_safety::step::{
    STEP_STALE, StepDecision, StepWitnessFacts, decide_step, host_matches_lease, url_query_acts,
};
use nunchiro_vocab::{
    AccessRow, AgentAccess, AgentKind, BrowserAccess, ClassifiedRequest, EffectiveGrants,
    HUMAN_ONLY, HandsAccess, HomeLockedAccess, NativeMcp, OwnerAccess, PeerAccess,
    PermissionChoice, SeatClass, TokenAccess,
};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SampleReq {
    Status,
    SocketOp,
    RelayOp,
}

impl ClassifiedRequest for SampleReq {
    fn access(&self) -> AccessRow {
        match self {
            Self::Status => HUMAN_ONLY,
            Self::SocketOp => AccessRow {
                owner: OwnerAccess::SocketOnly,
                ..HUMAN_ONLY
            },
            Self::RelayOp => AccessRow {
                owner: OwnerAccess::RelayOnly,
                ..HUMAN_ONLY
            },
        }
    }
}

#[test]
fn authorize_enforces_human_only_default_deny_and_mints_witness() {
    let authed: Authorized<SampleReq> = authorize(SampleReq::Status, CallerClass::OwnerWindow)
        .expect("owner window allowed on HUMAN_ONLY");
    assert_eq!(*authed.request(), SampleReq::Status);
    assert_eq!(authed.access(), HUMAN_ONLY);
    assert_eq!(authed.caller(), CallerClass::OwnerWindow);
    assert_eq!(authed.into_request(), SampleReq::Status);

    let _ = authorize(SampleReq::Status, CallerClass::OwnerSocket)
        .expect("owner socket allowed on HUMAN_ONLY");
    let _ = authorize(SampleReq::Status, CallerClass::OwnerApp)
        .expect("owner app allowed on HUMAN_ONLY");
    let _ = authorize(SampleReq::Status, CallerClass::VerifiedRelay)
        .expect("verified relay allowed on HUMAN_ONLY");
    let _ = authorize(SampleReq::SocketOp, CallerClass::VerifiedRelay)
        .expect("verified relay allowed on SocketOnly");
    let _ = authorize(SampleReq::RelayOp, CallerClass::VerifiedRelay)
        .expect("verified relay allowed on RelayOnly");
    assert_eq!(
        authorize(SampleReq::RelayOp, CallerClass::OwnerSocket),
        Err(AuthRefusal::RelayOnly)
    );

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
    assert_eq!(
        check_access(HUMAN_ONLY, CallerClass::Hands),
        Err(AuthRefusal::HandsDenied)
    );
    assert_eq!(AuthRefusal::HandsDenied.code(), "hands_denied");
    let hands_allowed = AccessRow {
        hands: HandsAccess::Allow,
        ..HUMAN_ONLY
    };
    assert_eq!(check_access(hands_allowed, CallerClass::Hands), Ok(()));
}

#[test]
fn pure_step_classifier_handles_covered_pay_witness_and_leases() {
    let base = StepWitnessFacts {
        covered: None,
        point: Some((12.5, 34.0)),
        commit: false,
        pay: false,
        state_hash: "abcd",
        owner_witness: None,
    };
    assert_eq!(decide_step(&base), StepDecision::Press(Some((12.5, 34.0))));

    // Covered control always refuses and strips control chars.
    let covered = StepWitnessFacts {
        covered: Some("overlay\x07\nbadge"),
        ..base
    };
    match decide_step(&covered) {
        StepDecision::Refuse(msg) => {
            assert!(msg.starts_with("covered: the control is under overlaybadge now;"));
        }
        other => panic!("expected covered refusal, got {other:?}"),
    }

    // Non-commit with stale witness refuses step_stale.
    let no_longer_commits = StepWitnessFacts {
        owner_witness: Some("abcd"),
        ..base
    };
    match decide_step(&no_longer_commits) {
        StepDecision::Refuse(msg) => assert!(msg.starts_with(STEP_STALE), "{msg}"),
        other => panic!("expected step_stale refusal, got {other:?}"),
    }

    // Pay always hands off to owner, even if an owner_witness matches.
    let pay = StepWitnessFacts {
        commit: true,
        pay: true,
        owner_witness: Some("abcd"),
        ..base
    };
    assert_eq!(decide_step(&pay), StepDecision::Pay);

    // Commit without witness raises Step; matching witness presses; mismatched refuses step_stale.
    let commit = StepWitnessFacts {
        commit: true,
        ..base
    };
    assert_eq!(decide_step(&commit), StepDecision::Step("abcd".into()));
    assert_eq!(
        decide_step(&StepWitnessFacts {
            owner_witness: Some("abcd"),
            ..commit
        }),
        StepDecision::Press(Some((12.5, 34.0)))
    );
    match decide_step(&StepWitnessFacts {
        owner_witness: Some("different"),
        ..commit
    }) {
        StepDecision::Refuse(msg) => assert!(msg.starts_with(STEP_STALE), "{msg}"),
        other => panic!("expected step_stale refusal, got {other:?}"),
    }

    // Empty state_hash fails closed.
    match decide_step(&StepWitnessFacts {
        state_hash: "",
        ..commit
    }) {
        StepDecision::Refuse(msg) => assert!(msg.starts_with(STEP_STALE), "{msg}"),
        other => panic!("expected fail-closed refusal on empty hash, got {other:?}"),
    }

    // Exact host lease matching (never subdomains, never empty).
    assert!(host_matches_lease("example.com", Some("example.com")));
    assert!(host_matches_lease("Example.COM.", Some("example.com")));
    assert!(!host_matches_lease("sub.example.com", Some("example.com")));
    assert!(!host_matches_lease("", Some("")));
    assert!(!host_matches_lease("example.com", None));

    // Query strings (including in fragment routes) act.
    assert!(url_query_acts("https://example.com/do?ok=1"));
    assert!(url_query_acts("https://example.com/#/confirm?id=1"));
    assert!(!url_query_acts("https://example.com/home"));
}

#[test]
fn verified_relay_owner_access_matrix() {
    let cases = [
        (OwnerAccess::Any, Ok(())),
        (OwnerAccess::SocketOnly, Ok(())),
        (OwnerAccess::RelayOnly, Ok(())),
        (OwnerAccess::WindowOnly, Err(AuthRefusal::WindowOnly)),
        (OwnerAccess::AppOnly, Err(AuthRefusal::AppOnly)),
        (OwnerAccess::SessionOnly, Err(AuthRefusal::SessionOnly)),
    ];
    for (owner, expected) in cases {
        let row = AccessRow {
            owner,
            ..HUMAN_ONLY
        };
        assert_eq!(
            check_access(row, CallerClass::VerifiedRelay),
            expected,
            "VerifiedRelay on OwnerAccess::{owner:?}"
        );
    }

    let socket_only = AccessRow {
        owner: OwnerAccess::SocketOnly,
        ..HUMAN_ONLY
    };
    assert_eq!(check_access(socket_only, CallerClass::OwnerSocket), Ok(()));
    assert_eq!(check_access(socket_only, CallerClass::OwnerApp), Ok(()));
    assert_eq!(
        check_access(socket_only, CallerClass::VerifiedRelay),
        Ok(())
    );
    assert_eq!(
        check_access(socket_only, CallerClass::OwnerWindow),
        Err(AuthRefusal::SocketOnly)
    );

    let relay_only = AccessRow {
        owner: OwnerAccess::RelayOnly,
        ..HUMAN_ONLY
    };
    assert_eq!(
        check_access(relay_only, CallerClass::OwnerWindow),
        Err(AuthRefusal::RelayOnly)
    );
    assert_eq!(
        check_access(relay_only, CallerClass::OwnerSocket),
        Err(AuthRefusal::RelayOnly)
    );
    assert_eq!(
        check_access(relay_only, CallerClass::OwnerApp),
        Err(AuthRefusal::RelayOnly)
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
        allow_home_connectors: true,
        is_setup_line: false,
        is_seat_skill_get: false,
        is_outbox_command: false,
        is_verified_home_only_server: false,
    };
    assert_eq!(decide_facts(&base), Decision::Mode);
    let permit = decide_verdict(&base).expect("Read defers to Mode");
    assert_eq!(permit.tool(), "Read");
    assert_eq!(permit.command(), None);
    assert_eq!(permit.decision(), Decision::Mode);
    assert_eq!(permit.consume(), ("Read".to_string(), None, Decision::Mode));

    // Bash command bound into HomeLockPermit and returned by consume().
    let stage_facts = HomeLockFacts {
        tool: "Bash",
        command: Some("nunchiro outbox stage --tool t"),
        ..base
    };
    let stage_permit = decide_verdict(&stage_facts).expect("outbox stage allowed");
    assert_eq!(stage_permit.tool(), "Bash");
    assert_eq!(
        stage_permit.command(),
        Some("nunchiro outbox stage --tool t")
    );
    let (tool, cmd, dec) = stage_permit.consume();
    assert_eq!(tool, "Bash");
    assert_eq!(cmd.as_deref(), Some("nunchiro outbox stage --tool t"));
    assert!(matches!(dec, Decision::Allow(_)));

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

    let outbox_target = OutwardTarget {
        sink: OutwardSink::OutboxEmit,
        target_id: "card-42".into(),
        payload_fingerprint: "sha256:abcd".into(),
    };
    let local_target = OutwardTarget {
        sink: OutwardSink::SubprocessSpawn,
        target_id: "proc-7".into(),
        payload_fingerprint: "sha256:abcd".into(),
    };

    // Empty target fails closed.
    let empty_target = OutwardFacts {
        tool: "Bash",
        command: Some("git status"),
        in_home: false,
        target: OutwardTarget {
            target_id: "   ".into(),
            ..local_target.clone()
        },
        owner_approved_fingerprint: None,
    };
    assert_eq!(
        decide_outward(&empty_target),
        Err(OutwardRefusal::EmptyTarget)
    );

    // Non-outward local sink command mints a permit without owner approval, recording NotRequired.
    let safe_facts = OutwardFacts {
        tool: "Bash",
        command: Some("git status"),
        in_home: false,
        target: local_target.clone(),
        owner_approved_fingerprint: None,
    };
    let permit = decide_outward(&safe_facts).expect("safe local command permitted");
    assert_eq!(permit.tool(), "Bash");
    assert_eq!(permit.command(), Some("git status"));
    assert_eq!(permit.classification(), None);
    assert_eq!(permit.approval(), OutwardApproval::NotRequired);
    assert_eq!(permit.consume(), local_target);

    // Outward call without owner approval is refused.
    let unapproved = OutwardFacts {
        tool: "Bash",
        command: Some("cargo publish"),
        in_home: false,
        target: outbox_target.clone(),
        owner_approved_fingerprint: None,
    };
    assert_eq!(
        decide_outward(&unapproved),
        Err(OutwardRefusal::ApprovalRequired {
            kind: Some(Kind::Publish),
            reason: Kind::Publish.reason(),
        })
    );

    // Mismatched or whitespace-only fingerprint is refused.
    let mismatched = OutwardFacts {
        owner_approved_fingerprint: Some("sha256:other"),
        ..unapproved.clone()
    };
    assert_eq!(
        decide_outward(&mismatched),
        Err(OutwardRefusal::TargetMismatch {
            kind: Some(Kind::Publish),
        })
    );
    let blank_approval = OutwardFacts {
        owner_approved_fingerprint: Some("   "),
        ..unapproved.clone()
    };
    assert_eq!(
        decide_outward(&blank_approval),
        Err(OutwardRefusal::TargetMismatch {
            kind: Some(Kind::Publish),
        })
    );

    // Exact matching fingerprint mints a target-and-command-bound consuming permit.
    let approved = OutwardFacts {
        owner_approved_fingerprint: Some("sha256:abcd"),
        ..unapproved
    };
    let permit = decide_outward(&approved).expect("exact fingerprint permitted");
    assert_eq!(permit.tool(), "Bash");
    assert_eq!(permit.command(), Some("cargo publish"));
    assert_eq!(permit.classification(), Some(Kind::Publish));
    assert_eq!(permit.approval(), OutwardApproval::OwnerApproved);
    assert_eq!(permit.target().target_id, "card-42");
    let consumed = permit.consume();
    assert_eq!(consumed.payload_fingerprint, "sha256:abcd");
}

#[test]
fn outward_rejects_blank_fingerprint_and_unapproved_outbox_emit() {
    let whitespace_fp = OutwardFacts {
        tool: "Bash",
        command: Some("cargo publish"),
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::OutboxEmit,
            target_id: "card-99".into(),
            payload_fingerprint: "   ".into(),
        },
        owner_approved_fingerprint: Some("   "),
    };
    assert_eq!(
        decide_outward(&whitespace_fp),
        Err(OutwardRefusal::EmptyPayloadFingerprint),
        "whitespace-only payload_fingerprint must be rejected"
    );

    let unapproved_outbox = OutwardFacts {
        tool: "Bash",
        command: Some("git status"),
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::OutboxEmit,
            target_id: "card-100".into(),
            payload_fingerprint: "sha256:1234".into(),
        },
        owner_approved_fingerprint: None,
    };
    assert!(
        matches!(
            decide_outward(&unapproved_outbox),
            Err(OutwardRefusal::ApprovalRequired { kind: None, .. })
        ),
        "OutboxEmit must unconditionally require owner approval even if tool is unclassified"
    );

    let approved_outbox = OutwardFacts {
        owner_approved_fingerprint: Some("sha256:1234"),
        ..unapproved_outbox
    };
    let permit = decide_outward(&approved_outbox).expect("approved outbox emit permitted");
    assert_eq!(permit.approval(), OutwardApproval::OwnerApproved);
    assert_eq!(permit.classification(), None);
    assert_eq!(permit.consume().target_id, "card-100");
}

#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]
fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]
fn workspace_root() -> PathBuf {
    crate_root()
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn is_rust_ident_start(ch: char) -> bool {
    ch == '_' || ch.is_alphabetic()
}

fn is_rust_ident_cont(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

fn consume_rust_ident(src: &str, mut i: usize) -> usize {
    while let Some(ch) = src[i..].chars().next() {
        if is_rust_ident_cont(ch) {
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    i
}

/// Consumes any ASCII identifier suffix immediately following a string, raw string, or char literal
/// (`"foo"r`, `'a'r`, `r#"foo"#r`), matching `rustc_lexer::eat_literal_suffix`.
/// Non-ASCII bytes are left intact so the strict ASCII code validator rejects them.
fn consume_ascii_literal_suffix(b: &[u8], mut i: usize, out: &mut Vec<u8>) -> usize {
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
        out.push(b' ');
        i += 1;
    }
    i
}

fn strip_and_validate_ascii_code(text: &str, label: &str) -> Result<String, String> {
    if text.starts_with('\u{feff}') {
        return Err(format!("forbidden UTF-8 BOM at start of {label}"));
    }
    if text.starts_with("#!") && !text.starts_with("#![") {
        return Err(format!("forbidden shebang line at start of {label}"));
    }
    let code = strip_comments_and_strings(text);
    if let Some(&bad) = code.as_bytes().iter().find(|&&byte| {
        !byte.is_ascii() || byte == 0x7f || (byte < 0x20 && !matches!(byte, b'\t' | b'\n' | b'\r'))
    }) {
        return Err(format!(
            "forbidden non-ASCII or control byte 0x{bad:02x} outside comments/strings in {label}"
        ));
    }
    Ok(code)
}

fn strip_comments_and_strings(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let rest = &b[i..];
        if rest.starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
        } else if rest.starts_with(b"/*") {
            let mut depth = 0usize;
            while i < b.len() {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    out.extend_from_slice(b"  ");
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    out.extend_from_slice(b"  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    let ch = src[i..].chars().next().expect("valid utf-8");
                    let len = ch.len_utf8();
                    if ch == '\n' {
                        out.push(b'\n');
                    } else {
                        out.resize(out.len() + len, b' ');
                    }
                    i += len;
                }
            }
        } else if (b[i] == b'r' || ((b[i] == b'b' || b[i] == b'c') && b.get(i + 1) == Some(&b'r')))
            && let Some(r_pos) = Some(if b[i] == b'r' { i } else { i + 1 })
            && let Some(hashes) = b[r_pos + 1..].iter().position(|&c| c != b'#')
            && b.get(r_pos + 1 + hashes) == Some(&b'"')
        {
            let mut close = Vec::with_capacity(1 + hashes);
            close.push(b'"');
            close.resize(1 + hashes, b'#');
            let start = r_pos + 2 + hashes;
            let end = b[start..]
                .windows(close.len())
                .position(|w| w == close.as_slice())
                .map_or(b.len(), |p| start + p + close.len());
            for &c in &b[i..end] {
                out.push(if c == b'\n' { b'\n' } else { b' ' });
            }
            i = consume_ascii_literal_suffix(b, end, &mut out);
        } else if b[i] == b'"' || ((b[i] == b'b' || b[i] == b'c') && b.get(i + 1) == Some(&b'"')) {
            let start = if b[i] == b'"' { i + 1 } else { i + 2 };
            out.resize(out.len() + (start - i), b' ');
            i = start;
            while i < b.len() && b[i] != b'"' {
                let step = if b[i] == b'\\' {
                    1 + src[i + 1..].chars().next().map_or(0, char::len_utf8)
                } else {
                    src[i..].chars().next().map_or(1, char::len_utf8)
                };
                for &c in &b[i..(i + step).min(b.len())] {
                    out.push(if c == b'\n' { b'\n' } else { b' ' });
                }
                i = (i + step).min(b.len());
            }
            if i < b.len() {
                out.push(b' ');
                i += 1;
                i = consume_ascii_literal_suffix(b, i, &mut out);
            }
        } else if b[i] == b'r'
            && b.get(i + 1) == Some(&b'#')
            && src[i + 2..].chars().next().is_some_and(is_rust_ident_start)
        {
            let end = consume_rust_ident(src, i + 2);
            out.extend_from_slice(&b[i..end]);
            i = end;
        } else if b[i] == b'\''
            && let Some(ch) = src[i + 1..].chars().next()
            && (ch == '\\' || src[i + 1 + ch.len_utf8()..].starts_with('\''))
        {
            let from = i + 1 + ch.len_utf8() + usize::from(ch == '\\');
            let end = b[from..]
                .iter()
                .position(|&q| q == b'\'')
                .map_or(b.len(), |p| from + p + 1);
            out.resize(out.len() + (end - i), b' ');
            i = consume_ascii_literal_suffix(b, end, &mut out);
        } else if b[i] == b'\'' {
            if b[i + 1..].starts_with(b"r#")
                && src[i + 3..].chars().next().is_some_and(is_rust_ident_start)
            {
                let end = consume_rust_ident(src, i + 3);
                out.extend_from_slice(&b[i..end]);
                i = end;
            } else if src[i + 1..].chars().next().is_some_and(is_rust_ident_start) {
                let end = consume_rust_ident(src, i + 1);
                out.extend_from_slice(&b[i..end]);
                i = end;
            } else {
                out.push(b'\'');
                i += 1;
            }
        } else if src[i..].chars().next().is_some_and(is_rust_ident_cont) {
            let end = consume_rust_ident(src, i);
            out.extend_from_slice(&b[i..end]);
            i = end;
        } else {
            let ch = src[i..].chars().next().expect("valid utf-8");
            let len = ch.len_utf8();
            out.extend_from_slice(&b[i..i + len]);
            i += len;
        }
    }
    String::from_utf8(out).expect("utf-8 preserved")
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Ident(String),
    ColonColon,
    Punct(char),
}

fn tokenize_rust(code: &str) -> Vec<Tok> {
    let b = code.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
        } else if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            toks.push(Tok::Ident(code[start..i].to_string()));
        } else if b[i..].starts_with(b"::") {
            toks.push(Tok::ColonColon);
            i += 2;
        } else {
            toks.push(Tok::Punct(b[i] as char));
            i += 1;
        }
    }
    toks
}

fn parse_manifest_sections(manifest: &str) -> (Vec<(String, String)>, Vec<String>, Vec<String>) {
    let mut section: Vec<String> = Vec::new();
    let mut deps = Vec::new();
    let mut dev_deps = Vec::new();
    let mut build_deps = Vec::new();
    for line in manifest.lines() {
        let trimmed = strip_toml_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(inner) = trimmed
            .strip_prefix("[[")
            .and_then(|s| s.strip_suffix("]]"))
            .or_else(|| trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')))
        {
            section = split_toml_key_path(inner);
            match section.first().map(String::as_str) {
                Some("dependencies") if section.len() >= 2 => {
                    deps.push((section[1].clone(), String::new()));
                }
                Some("dev-dependencies") if section.len() >= 2 => {
                    dev_deps.push(section[1].clone());
                }
                Some("build-dependencies") if section.len() >= 2 => {
                    build_deps.push(section[1].clone());
                }
                _ => {}
            }
            continue;
        }
        if let Some((key, val)) = trimmed.split_once('=') {
            let base_key = split_toml_key_path(key)
                .into_iter()
                .next()
                .unwrap_or_default();
            let v = val.trim().to_string();
            match section.as_slice() {
                [s] if s == "dependencies" => deps.push((base_key, v)),
                [s] if s == "dev-dependencies" => dev_deps.push(base_key),
                [s] if s == "build-dependencies" => build_deps.push(base_key),
                _ => {}
            }
        }
    }
    (deps, dev_deps, build_deps)
}

fn strip_toml_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
        } else if in_single {
            if b == b'\'' {
                in_single = false;
            }
        } else {
            match b {
                b'"' => in_double = true,
                b'\'' => in_single = true,
                b'#' => return &line[..i],
                _ => {}
            }
        }
        i += 1;
    }
    line
}

fn split_toml_key_path(raw: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for ch in raw.chars() {
        if in_double {
            if escaped {
                cur.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            } else {
                cur.push(ch);
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                cur.push(ch);
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '.' => {
                    parts.push(cur.trim().to_string());
                    cur.clear();
                }
                _ => cur.push(ch),
            }
        }
    }
    if !cur.trim().is_empty() || !parts.is_empty() {
        parts.push(cur.trim().to_string());
    }
    parts
}

fn strip_toml_comment_strict<'a>(line: &'a str, crate_name: &str) -> Result<&'a str, String> {
    let bytes = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if !in_single && !in_double {
            if b == b'#' {
                return Ok(&line[..i]);
            }
            if bytes[i..].starts_with(b"\"\"\"") || bytes[i..].starts_with(b"'''") {
                return Err(format!(
                    "{crate_name} Cargo.toml must not contain multi-line triple-quoted strings"
                ));
            }
            if b == b'\\' {
                return Err(format!(
                    "{crate_name} Cargo.toml must not contain backslash escapes"
                ));
            }
            if b == b'"' {
                in_double = true;
            } else if b == b'\'' {
                in_single = true;
            }
        } else if in_double {
            if b == b'\\' {
                return Err(format!(
                    "{crate_name} Cargo.toml must not contain backslash escapes"
                ));
            }
            if b == b'"' {
                in_double = false;
            }
        } else {
            if b == b'\\' {
                return Err(format!(
                    "{crate_name} Cargo.toml must not contain backslash escapes"
                ));
            }
            if b == b'\'' {
                in_single = false;
            }
        }
        i += 1;
    }
    if in_single || in_double {
        return Err(format!(
            "{crate_name} Cargo.toml has unterminated string literal on line: `{line}`"
        ));
    }
    Ok(line)
}

fn check_balanced_toml_delimiters(code: &str, crate_name: &str) -> Result<(), String> {
    let mut in_single = false;
    let mut in_double = false;
    let mut stack: Vec<u8> = Vec::new();
    for &b in code.as_bytes() {
        if in_double {
            if b == b'"' {
                in_double = false;
            }
        } else if in_single {
            if b == b'\'' {
                in_single = false;
            }
        } else {
            match b {
                b'"' => in_double = true,
                b'\'' => in_single = true,
                b'[' | b'{' => stack.push(b),
                b']' | b'}' => {
                    let expected = if b == b']' { b'[' } else { b'{' };
                    if stack.pop() != Some(expected) {
                        return Err(format!(
                            "{crate_name} Cargo.toml has unbalanced brackets/braces on line: `{code}`"
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    if !stack.is_empty() {
        return Err(format!(
            "{crate_name} Cargo.toml has unbalanced brackets/braces on line: `{code}`"
        ));
    }
    Ok(())
}

fn is_bare_toml_ident(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_toml_string_literal(s: &str) -> bool {
    let t = s.trim();
    if let Some(inner) = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        !inner.contains('"') && !inner.contains('\\')
    } else if let Some(inner) = t.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
        !inner.contains('\'') && !inner.contains('\\')
    } else {
        false
    }
}

fn split_top_level_once(s: &str, delim: u8) -> Option<(&str, &str)> {
    let mut in_single = false;
    let mut in_double = false;
    let mut depth = 0usize;
    for (i, &b) in s.as_bytes().iter().enumerate() {
        if in_double {
            if b == b'"' {
                in_double = false;
            }
        } else if in_single {
            if b == b'\'' {
                in_single = false;
            }
        } else {
            match b {
                b'"' => in_double = true,
                b'\'' => in_single = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth = depth.saturating_sub(1),
                c if c == delim && depth == 0 => return Some((&s[..i], &s[i + 1..])),
                _ => {}
            }
        }
    }
    None
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, &b) in s.as_bytes().iter().enumerate() {
        if in_double {
            if b == b'"' {
                in_double = false;
            }
        } else if in_single {
            if b == b'\'' {
                in_single = false;
            }
        } else {
            match b {
                b'"' => in_double = true,
                b'\'' => in_single = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    parts.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    parts.push(&s[start..]);
    parts
}

fn is_toml_string_array(s: &str) -> bool {
    let Some(inner) = s.trim().strip_prefix('[').and_then(|x| x.strip_suffix(']')) else {
        return false;
    };
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return true;
    }
    let items = split_top_level_commas(trimmed);
    items.iter().enumerate().all(|(idx, item)| {
        let item = item.trim();
        (item.is_empty() && idx + 1 == items.len()) || is_toml_string_literal(item)
    })
}

fn is_simple_toml_value(val: &str) -> bool {
    matches!(val, "true" | "false") || is_toml_string_literal(val) || is_toml_string_array(val)
}

fn validate_dep_inline_table(
    crate_name: &str,
    section: &str,
    dep_key: &str,
    rhs: &str,
) -> Result<(), String> {
    let Some(inner) = rhs.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return Err(format!(
            "{crate_name} Cargo.toml has malformed inline table for `{dep_key}`"
        ));
    };
    let inner = inner.trim();
    if inner.is_empty() {
        return Err(format!(
            "{crate_name} Cargo.toml has empty inline table for `{dep_key}`"
        ));
    }
    let is_safety_vocab_dep = crate_name == "nunchiro-safety"
        && section == "[dependencies]"
        && dep_key == "nunchiro-vocab";
    let mut vocab_path_count = 0usize;
    for entry in split_top_level_commas(inner) {
        let entry = entry.trim();
        let Some((k, v)) = split_top_level_once(entry, b'=') else {
            return Err(format!(
                "{crate_name} Cargo.toml has malformed dependency entry `{entry}` for `{dep_key}`"
            ));
        };
        let k = k.trim();
        let v = v.trim();
        if !is_bare_toml_ident(k) {
            return Err(format!(
                "{crate_name} Cargo.toml has non-bare dependency key `{k}` for `{dep_key}`"
            ));
        }
        if is_safety_vocab_dep {
            if k == "path" && v == "\"../nunchiro-vocab\"" {
                vocab_path_count += 1;
                if vocab_path_count > 1 {
                    return Err(format!(
                        "{crate_name} Cargo.toml has duplicate `path` key for `{dep_key}`"
                    ));
                }
                continue;
            }
            return Err(format!(
                "{crate_name} Cargo.toml allows only `path = \"../nunchiro-vocab\"` for `{dep_key}`; got `{k} = {v}`"
            ));
        }
        match k {
            "version" | "package" if is_toml_string_literal(v) => {}
            "optional" | "workspace" | "default-features" if matches!(v, "true" | "false") => {}
            "features" if is_toml_string_array(v) => {}
            "path"
                if section == "[dependencies]"
                    && crate_name != "nunchiro-vocab"
                    && dep_key == "nunchiro-vocab"
                    && v == "\"../nunchiro-vocab\"" => {}
            _ => {
                return Err(format!(
                    "{crate_name} Cargo.toml has disallowed dependency setting `{k} = {v}` for `{dep_key}`"
                ));
            }
        }
    }
    if is_safety_vocab_dep && vocab_path_count != 1 {
        return Err(format!(
            "{crate_name} Cargo.toml must specify `path = \"../nunchiro-vocab\"` for `{dep_key}`"
        ));
    }
    Ok(())
}

fn check_manifest_no_custom_build_or_lib_path(
    manifest: &str,
    crate_name: &str,
) -> Result<(), String> {
    const ALLOWED_SECTIONS: [&str; 4] = [
        "[package]",
        "[dependencies]",
        "[dev-dependencies]",
        "[features]",
    ];
    const ALLOWED_PACKAGE_KEYS: [&str; 10] = [
        "name",
        "version",
        "version.workspace",
        "edition",
        "edition.workspace",
        "license",
        "license.workspace",
        "description",
        "publish",
        "rust-version",
    ];

    let mut section: Option<&str> = None;
    for line in manifest.lines() {
        let code = strip_toml_comment_strict(line, crate_name)?;
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains('\\') || trimmed.contains("\"\"\"") || trimmed.contains("'''") {
            return Err(format!(
                "{crate_name} Cargo.toml contains forbidden escape or multi-line string syntax"
            ));
        }
        check_balanced_toml_delimiters(trimmed, crate_name)?;

        if trimmed.starts_with('[') {
            if ALLOWED_SECTIONS.contains(&trimmed) {
                section = Some(trimmed);
                continue;
            }
            return Err(format!(
                "{crate_name} Cargo.toml has disallowed section header `{trimmed}`"
            ));
        }

        let Some(sec) = section else {
            return Err(format!(
                "{crate_name} Cargo.toml has key outside allowed section: `{trimmed}`"
            ));
        };
        let Some((lhs, rhs)) = split_top_level_once(trimmed, b'=') else {
            return Err(format!(
                "{crate_name} Cargo.toml has unexpected line outside key=value form: `{trimmed}`"
            ));
        };
        let key = lhs.trim();
        let val = rhs.trim();
        match sec {
            "[package]" => {
                if !ALLOWED_PACKAGE_KEYS.contains(&key) {
                    return Err(format!(
                        "{crate_name} Cargo.toml has disallowed `[package]` key `{key}`"
                    ));
                }
                if !is_simple_toml_value(val) {
                    return Err(format!(
                        "{crate_name} Cargo.toml has disallowed `[package]` value for `{key}`: `{val}`"
                    ));
                }
            }
            "[features]" => {
                if !is_bare_toml_ident(key) || !is_toml_string_array(val) {
                    return Err(format!(
                        "{crate_name} Cargo.toml has disallowed `[features]` entry: `{trimmed}`"
                    ));
                }
                if key == "default"
                    && !val
                        .trim()
                        .strip_prefix('[')
                        .and_then(|s| s.strip_suffix(']'))
                        .is_some_and(|inner| inner.trim().is_empty())
                {
                    return Err(format!(
                        "{crate_name} Cargo.toml must keep `[features] default` empty (got `{val}`)"
                    ));
                }
            }
            "[dependencies]" | "[dev-dependencies]" => {
                if crate_name == "nunchiro-safety" && sec == "[dependencies]" {
                    if key != "nunchiro-vocab" || !(val.starts_with('{') && val.ends_with('}')) {
                        return Err(format!(
                            "{crate_name} Cargo.toml `[dependencies]` must declare only `nunchiro-vocab = {{ path = \"../nunchiro-vocab\" }}`; got `{trimmed}`"
                        ));
                    }
                    validate_dep_inline_table(crate_name, sec, key, val)?;
                } else if let Some(crate_key) = key.strip_suffix(".workspace") {
                    if !is_bare_toml_ident(crate_key) || !matches!(val, "true" | "false") {
                        return Err(format!(
                            "{crate_name} Cargo.toml has disallowed `{sec}` workspace entry: `{trimmed}`"
                        ));
                    }
                } else if !is_bare_toml_ident(key) {
                    return Err(format!(
                        "{crate_name} Cargo.toml has disallowed `{sec}` key `{key}`"
                    ));
                } else if val.starts_with('{') && val.ends_with('}') {
                    validate_dep_inline_table(crate_name, sec, key, val)?;
                } else if !is_toml_string_literal(val) {
                    return Err(format!(
                        "{crate_name} Cargo.toml has disallowed `{sec}` value for `{key}`: `{val}`"
                    ));
                }
            }
            _ => unreachable!("section validated against ALLOWED_SECTIONS"),
        }
    }
    Ok(())
}

fn has_inner_no_std_attr(toks: &[Tok]) -> bool {
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut brace_depth = 0usize;
    for (i, tok) in toks.iter().enumerate() {
        match tok {
            Tok::Punct('(') => paren_depth += 1,
            Tok::Punct(')') => paren_depth = paren_depth.saturating_sub(1),
            Tok::Punct('[') => bracket_depth += 1,
            Tok::Punct(']') => bracket_depth = bracket_depth.saturating_sub(1),
            Tok::Punct('{') => brace_depth += 1,
            Tok::Punct('}') => brace_depth = brace_depth.saturating_sub(1),
            Tok::Punct('#')
                if paren_depth == 0
                    && bracket_depth == 0
                    && brace_depth == 0
                    && toks.get(i..i + 5)
                        == Some(&[
                            Tok::Punct('#'),
                            Tok::Punct('!'),
                            Tok::Punct('['),
                            Tok::Ident("no_std".into()),
                            Tok::Punct(']'),
                        ]) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn audit_source_file_purity(
    text: &str,
    is_lib_rs: bool,
    label: &str,
    forbid_token_ranges: &[(usize, usize)],
) -> Result<(), String> {
    const ALLOWED_LIB_MODS: [&str; 9] = [
        "authority",
        "authorize",
        "caps",
        "grants",
        "hands",
        "home_lock",
        "outward",
        "secret",
        "step",
    ];
    const ALLOWED_LIB_MOD_LINES: [&str; 9] = [
        "pub mod authority;",
        "pub mod authorize;",
        "pub mod caps;",
        "pub mod grants;",
        "pub mod hands;",
        "pub mod home_lock;",
        "pub mod outward;",
        "pub mod secret;",
        "pub mod step;",
    ];
    const ALLOWED_STEP_MODS: [&str; 2] = ["labels", "structure"];
    const ALLOWED_STEP_MOD_LINES: [&str; 2] = ["pub mod labels;", "pub mod structure;"];
    let is_step_rs =
        !is_lib_rs && (label.ends_with("/src/step.rs") || label.ends_with("\\src\\step.rs"));

    let code = strip_and_validate_ascii_code(text, label)?;
    let toks = tokenize_rust(&code);

    // 1. Forbid `#[allow(`, `#![allow(`, `#[path`, `#![path`, and nested `allow(` / `path =`
    //    inside any attribute (e.g. `#[cfg_attr(..., path = "...")]`).
    for w in 0..toks.len() {
        if toks[w] != Tok::Punct('#') {
            continue;
        }
        let next = if toks.get(w + 1) == Some(&Tok::Punct('!')) {
            w + 2
        } else {
            w + 1
        };
        if toks.get(next) != Some(&Tok::Punct('[')) {
            continue;
        }
        if toks.get(next + 1) == Some(&Tok::Ident("path".into())) {
            return Err(format!("forbidden #[path] / #![path] attribute in {label}"));
        }
        let mut k = next + 1;
        let mut depth = 1usize;
        while k < toks.len() && depth > 0 {
            match &toks[k] {
                Tok::Punct('[') => depth += 1,
                Tok::Punct(']') => depth -= 1,
                Tok::Ident(id) if id == "allow" && toks.get(k + 1) == Some(&Tok::Punct('(')) => {
                    return Err(format!(
                        "forbidden #[allow(...)] / #![allow(...)] attribute in {label}"
                    ));
                }
                Tok::Ident(id) if id == "path" && toks.get(k + 1) == Some(&Tok::Punct('=')) => {
                    return Err(format!("forbidden `path = ...` attribute in {label}"));
                }
                _ => {}
            }
            k += 1;
        }
    }

    // 2. Compiler-enforced `#![no_std]`, zero `macro_rules`, strict `extern` & `mod` allowlists:
    //    - forbid ANY `std` or `macro_rules` identifier token anywhere in `src/`,
    //    - forbid ANY `extern` keyword except the single exact line `extern crate alloc;` in `lib.rs`,
    //    - forbid ANY `mod` keyword except the exact four `pub mod <name>;` lines in `lib.rs`.
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut extern_alloc_count = 0usize;
    let mut seen_lib_mods = [false; ALLOWED_LIB_MODS.len()];
    let mut seen_step_mods = [false; ALLOWED_STEP_MODS.len()];
    for (pos, tok) in toks.iter().enumerate() {
        match tok {
            Tok::Punct('(') => paren_depth += 1,
            Tok::Punct(')') => paren_depth = paren_depth.saturating_sub(1),
            Tok::Punct('[') => bracket_depth += 1,
            Tok::Punct(']') => bracket_depth = bracket_depth.saturating_sub(1),
            Tok::Punct('{') => brace_depth += 1,
            Tok::Punct('}') => brace_depth = brace_depth.saturating_sub(1),
            _ => {}
        }
        if tok == &Tok::Ident("macro_rules".into()) {
            return Err(format!(
                "forbidden `macro_rules` token in {label} (declarative macros are disallowed in nunchiro-safety/src)"
            ));
        }
        if tok == &Tok::Ident("std".into()) {
            return Err(format!(
                "forbidden `std` identifier in {label} (nunchiro-safety is #![no_std])"
            ));
        }
        if tok == &Tok::Ident("extern".into()) {
            let is_exact_alloc = is_lib_rs
                && paren_depth == 0
                && bracket_depth == 0
                && brace_depth == 0
                && toks.get(pos + 1) == Some(&Tok::Ident("crate".into()))
                && toks.get(pos + 2) == Some(&Tok::Ident("alloc".into()))
                && toks.get(pos + 3) == Some(&Tok::Punct(';'));
            if !is_exact_alloc {
                return Err(format!(
                    "forbidden `extern` keyword in {label} (only `extern crate alloc;` in lib.rs is allowed)"
                ));
            }
            extern_alloc_count += 1;
            if extern_alloc_count > 1 {
                return Err(format!(
                    "duplicate `extern crate alloc;` in {label} (must appear exactly once)"
                ));
            }
        }
        if tok == &Tok::Ident("mod".into()) {
            let valid_top_level_pub_mod = paren_depth == 0
                && bracket_depth == 0
                && brace_depth == 0
                && pos >= 1
                && toks.get(pos - 1) == Some(&Tok::Ident("pub".into()))
                && toks.get(pos + 2) == Some(&Tok::Punct(';'));
            if is_lib_rs && valid_top_level_pub_mod {
                let allowed_idx = match toks.get(pos + 1) {
                    Some(Tok::Ident(name)) => ALLOWED_LIB_MODS.iter().position(|&m| m == name),
                    _ => None,
                };
                let Some(mod_idx) = allowed_idx else {
                    return Err(format!(
                        "forbidden `mod` keyword in {label} (only allowlisted `pub mod <name>;` lines are allowed)"
                    ));
                };
                if seen_lib_mods[mod_idx] {
                    return Err(format!(
                        "duplicate `pub mod {};` in {label}",
                        ALLOWED_LIB_MODS[mod_idx]
                    ));
                }
                seen_lib_mods[mod_idx] = true;
            } else if is_step_rs && valid_top_level_pub_mod {
                let allowed_idx = match toks.get(pos + 1) {
                    Some(Tok::Ident(name)) => ALLOWED_STEP_MODS.iter().position(|&m| m == name),
                    _ => None,
                };
                let Some(mod_idx) = allowed_idx else {
                    return Err(format!(
                        "forbidden `mod` keyword in {label} (only `pub mod {{labels,structure}};` allowed in step.rs)"
                    ));
                };
                if seen_step_mods[mod_idx] {
                    return Err(format!(
                        "duplicate `pub mod {};` in {label}",
                        ALLOWED_STEP_MODS[mod_idx]
                    ));
                }
                seen_step_mods[mod_idx] = true;
            } else {
                return Err(format!(
                    "forbidden `mod` keyword in {label} (only exact allowlisted `pub mod <name>;` lines are allowed)"
                ));
            }
        }
    }
    if is_step_rs {
        let mod_lines: Vec<&str> = code
            .lines()
            .map(str::trim)
            .filter(|line| {
                tokenize_rust(line)
                    .iter()
                    .any(|t| t == &Tok::Ident("mod".into()))
            })
            .collect();
        for line in &mod_lines {
            if !ALLOWED_STEP_MOD_LINES.contains(line) {
                return Err(format!(
                    "{label} contains disallowed `mod` line `{line}` (only {ALLOWED_STEP_MOD_LINES:?} allowed)"
                ));
            }
        }
    }
    if is_lib_rs {
        if !has_inner_no_std_attr(&toks) {
            return Err(format!("{label} must declare unconditional `#![no_std]`"));
        }
        let extern_lines: Vec<&str> = code
            .lines()
            .map(str::trim)
            .filter(|line| {
                tokenize_rust(line)
                    .iter()
                    .any(|t| t == &Tok::Ident("extern".into()))
            })
            .collect();
        if extern_lines != vec!["extern crate alloc;"] {
            return Err(format!(
                "{label} must contain the single exact line `extern crate alloc;`; found: {extern_lines:?}"
            ));
        }
        let mod_lines: Vec<&str> = code
            .lines()
            .map(str::trim)
            .filter(|line| {
                tokenize_rust(line)
                    .iter()
                    .any(|t| t == &Tok::Ident("mod".into()))
            })
            .collect();
        for line in &mod_lines {
            if !ALLOWED_LIB_MOD_LINES.contains(line) {
                return Err(format!(
                    "{label} contains disallowed `mod` line `{line}` (only {ALLOWED_LIB_MOD_LINES:?} allowed)"
                ));
            }
        }
    }

    // 3. Token-scan for forbidden methods, macros, unsafe, and lint escape hatches.
    let in_lib_forbid = |pos: usize| {
        is_lib_rs
            && forbid_token_ranges
                .iter()
                .any(|&(a, b)| pos >= a && pos <= b)
    };
    for (pos, tok) in toks.iter().enumerate() {
        if let Tok::Ident(id) = tok {
            for banned in [
                "read_link",
                "is_symlink",
                "try_exists",
                "include_str",
                "include_bytes",
                "include",
                "option_env",
                "unsafe",
            ] {
                if id == banned {
                    return Err(format!("forbidden impure token `{banned}` in {label}"));
                }
            }
            if !in_lib_forbid(pos) {
                for banned_lint in [
                    "unsafe_code",
                    "disallowed_methods",
                    "disallowed_types",
                    "disallowed_macros",
                ] {
                    if id == banned_lint {
                        return Err(format!(
                            "unexpected lint token `{banned_lint}` outside #![forbid(...)] in {label}"
                        ));
                    }
                }
            }
            if toks.get(pos + 1) == Some(&Tok::Punct('!')) {
                for banned_macro in ["env", "println", "eprintln", "print", "eprint", "dbg"] {
                    if id == banned_macro {
                        return Err(format!(
                            "forbidden impure macro `{banned_macro}!` in {label}"
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn audit_vocab_source_purity(text: &str, label: &str) -> Result<(), String> {
    let code = strip_and_validate_ascii_code(text, label)?;
    let toks = tokenize_rust(&code);

    for w in 0..toks.len() {
        if toks[w] != Tok::Punct('#') {
            continue;
        }
        let next = if toks.get(w + 1) == Some(&Tok::Punct('!')) {
            w + 2
        } else {
            w + 1
        };
        if toks.get(next) != Some(&Tok::Punct('[')) {
            continue;
        }
        if toks.get(next + 1) == Some(&Tok::Ident("path".into())) {
            return Err(format!("forbidden #[path] / #![path] attribute in {label}"));
        }
        let mut k = next + 1;
        let mut depth = 1usize;
        while k < toks.len() && depth > 0 {
            match &toks[k] {
                Tok::Punct('[') => depth += 1,
                Tok::Punct(']') => depth -= 1,
                Tok::Ident(id) if id == "path" && toks.get(k + 1) == Some(&Tok::Punct('=')) => {
                    return Err(format!("forbidden `path = ...` attribute in {label}"));
                }
                _ => {}
            }
            k += 1;
        }
    }

    for tok in &toks {
        if let Tok::Ident(id) = tok {
            for banned in [
                "macro_rules",
                "macro_export",
                "include",
                "include_str",
                "include_bytes",
                "unsafe",
            ] {
                if id == banned {
                    return Err(format!(
                        "forbidden `{banned}` token in nunchiro-vocab source {label}"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The one dev-dependency, exactly as `Cargo.toml` declares it.
const PROPTEST_LINE: &str =
    r#"proptest = { version = "1.12", default-features = false, features = ["alloc", "no_std"] }"#;

#[test]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]
fn dependency_closure_allows_only_vocab() {
    use std::collections::{BTreeMap, BTreeSet};

    // Neither nunchiro-safety nor nunchiro-vocab may carry a build.rs script.
    assert!(
        !crate_root().join("build.rs").exists(),
        "nunchiro-safety must not have a build.rs"
    );
    assert!(
        !workspace_root()
            .join("crates/nunchiro-vocab/build.rs")
            .exists(),
        "nunchiro-vocab must not have a build.rs"
    );

    let manifest = std::fs::read_to_string(crate_root().join("Cargo.toml"))
        .expect("read nunchiro-safety Cargo.toml");
    check_manifest_no_custom_build_or_lib_path(&manifest, "nunchiro-safety")
        .expect("nunchiro-safety Cargo.toml manifest purity");
    let (deps, dev_deps, build_deps) = parse_manifest_sections(&manifest);
    let dep_names: Vec<&str> = deps.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        dep_names,
        vec!["nunchiro-vocab"],
        "nunchiro-safety must depend ONLY on nunchiro-vocab"
    );
    assert!(
        !deps[0].1.contains("schema"),
        "nunchiro-safety must not enable optional schema feature on nunchiro-vocab: {}",
        deps[0].1
    );
    assert_eq!(
        dev_deps,
        vec!["proptest"],
        "nunchiro-safety may declare only proptest as a dev-dependency"
    );
    assert!(
        manifest.lines().any(|l| l == PROPTEST_LINE),
        "proptest must stay without `std`, `fork` and its other default features: {PROPTEST_LINE}"
    );
    assert!(
        build_deps.is_empty(),
        "nunchiro-safety must not declare build-dependencies: {build_deps:?}"
    );

    // Verify nunchiro-vocab itself only requires serde (schemars strictly optional) and has no build-deps.
    let vocab_manifest =
        std::fs::read_to_string(workspace_root().join("crates/nunchiro-vocab/Cargo.toml"))
            .expect("read nunchiro-vocab Cargo.toml");
    check_manifest_no_custom_build_or_lib_path(&vocab_manifest, "nunchiro-vocab")
        .expect("nunchiro-vocab Cargo.toml manifest purity");
    let (vocab_deps, _vocab_dev, vocab_build) = parse_manifest_sections(&vocab_manifest);
    assert!(
        vocab_build.is_empty(),
        "nunchiro-vocab must not declare build-dependencies: {vocab_build:?}"
    );
    let mut vocab_required = Vec::new();
    let mut vocab_optional = Vec::new();
    for (k, v) in &vocab_deps {
        if v.contains("optional = true") {
            vocab_optional.push(k.as_str());
        } else {
            vocab_required.push(k.as_str());
        }
    }
    assert_eq!(
        vocab_required,
        vec!["serde"],
        "nunchiro-vocab required dependencies must be solely serde"
    );
    assert!(
        vocab_optional.iter().all(|k| *k == "schemars"),
        "unexpected optional dependency in nunchiro-vocab: {vocab_optional:?}"
    );

    // Parse full Cargo.lock dependency graph and walk the FULL transitive closure of nunchiro-safety.
    let lock = std::fs::read_to_string(workspace_root().join("Cargo.lock"))
        .expect("read workspace Cargo.lock");
    let mut graph: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for block in lock.split("[[package]]").skip(1) {
        let Some(name_line) = block.lines().find(|l| l.trim().starts_with("name = ")) else {
            continue;
        };
        let pkg_name = name_line
            .trim()
            .trim_start_matches("name = ")
            .trim_matches('"')
            .to_string();
        let entry = graph.entry(pkg_name).or_default();
        if let Some(dep_list) = block
            .split("dependencies = [")
            .nth(1)
            .and_then(|rest| rest.split(']').next())
        {
            for line in dep_list.lines() {
                let raw = line.trim().trim_end_matches(',').trim_matches('"');
                if !raw.is_empty()
                    && let Some(dep_name) = raw.split_whitespace().next()
                {
                    entry.insert(dep_name.to_string());
                }
            }
        }
    }

    let direct_lock_deps: Vec<&str> = graph
        .get("nunchiro-safety")
        .expect("nunchiro-safety present in Cargo.lock")
        .iter()
        .map(String::as_str)
        .collect();
    assert_eq!(
        direct_lock_deps,
        vec!["nunchiro-vocab", "proptest"],
        "Cargo.lock direct dependencies for nunchiro-safety must be solely nunchiro-vocab and the dev-only proptest"
    );

    // Cargo.lock does not mark dev edges. The manifest check above proves that proptest is a dev-dependency only, so
    // the runtime closures below leave that one edge out.
    graph
        .get_mut("nunchiro-safety")
        .expect("nunchiro-safety present in Cargo.lock")
        .remove("proptest");

    // Active runtime transitive closure (excluding nunchiro-vocab's verified-optional `schemars` edge):
    // must contain ONLY nunchiro-safety, nunchiro-vocab, serde, serde_core, serde_derive, and proc-macro helpers.
    let mut active_closure: BTreeSet<String> = BTreeSet::new();
    let mut stack = vec!["nunchiro-safety".to_string()];
    while let Some(cur) = stack.pop() {
        if !active_closure.insert(cur.clone()) {
            continue;
        }
        if let Some(children) = graph.get(&cur) {
            for dep in children {
                if cur == "nunchiro-vocab" && dep == "schemars" {
                    continue;
                }
                stack.push(dep.clone());
            }
        }
    }
    let allowed_active: BTreeSet<&str> = [
        "nunchiro-safety",
        "nunchiro-vocab",
        "serde",
        "serde_core",
        "serde_derive",
        "proc-macro2",
        "quote",
        "syn",
        "unicode-ident",
    ]
    .into_iter()
    .collect();
    let unexpected: Vec<&str> = active_closure
        .iter()
        .map(String::as_str)
        .filter(|name| !allowed_active.contains(name))
        .collect();
    assert!(
        unexpected.is_empty(),
        "unexpected transitive dependencies in nunchiro-safety closure: {unexpected:?} (full active: {active_closure:?})"
    );

    // Even the full Cargo.lock closure (including optional `schemars`) must contain ZERO I/O, OS,
    // network, process, or runtime crates.
    let mut full_closure: BTreeSet<String> = BTreeSet::new();
    let mut full_stack = vec!["nunchiro-safety".to_string()];
    while let Some(cur) = full_stack.pop() {
        if !full_closure.insert(cur.clone()) {
            continue;
        }
        if let Some(children) = graph.get(&cur) {
            for dep in children {
                full_stack.push(dep.clone());
            }
        }
    }
    for forbidden in [
        "nunchiro-wire",
        "nunchiro-core",
        "tokio",
        "tungstenite",
        "portable-pty",
        "libc",
        "mio",
        "socket2",
        "reqwest",
        "hyper",
        "rustix",
        "nix",
        "cc",
        "sha2",
        "toml",
        "ignore",
        "walkdir",
        "tempfile",
        "dirs",
    ] {
        assert!(
            !full_closure.contains(forbidden),
            "forbidden crate `{forbidden}` found in nunchiro-safety Cargo.lock closure: {full_closure:?}"
        );
    }
}

#[test]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]
fn purity_proof_bans_unsafe_and_io() {
    let root = crate_root();
    let lib_rs = std::fs::read_to_string(root.join("src/lib.rs")).expect("read src/lib.rs");
    let lib_code = strip_and_validate_ascii_code(&lib_rs, "src/lib.rs")
        .expect("nunchiro-safety/src/lib.rs ASCII purity");
    let lib_toks = tokenize_rust(&lib_code);
    assert!(
        has_inner_no_std_attr(&lib_toks),
        "nunchiro-safety/src/lib.rs must declare unconditional `#![no_std]`"
    );

    // Locate `#![forbid(...)]` in stripped lib.rs tokens and collect all forbidden lints.
    let mut forbid_lints: Vec<String> = Vec::new();
    let mut forbid_token_ranges: Vec<(usize, usize)> = Vec::new();
    let mut idx = 0;
    while idx + 4 < lib_toks.len() {
        if lib_toks[idx] == Tok::Punct('#')
            && lib_toks[idx + 1] == Tok::Punct('!')
            && lib_toks[idx + 2] == Tok::Punct('[')
            && lib_toks[idx + 3] == Tok::Ident("forbid".into())
            && lib_toks[idx + 4] == Tok::Punct('(')
        {
            let start = idx;
            let mut j = idx + 5;
            let mut cur = String::new();
            while j < lib_toks.len() && lib_toks[j] != Tok::Punct(')') {
                match &lib_toks[j] {
                    Tok::Ident(id) => cur.push_str(id),
                    Tok::ColonColon => cur.push_str("::"),
                    Tok::Punct(',') if !cur.is_empty() => {
                        forbid_lints.push(std::mem::take(&mut cur));
                    }
                    _ => {}
                }
                j += 1;
            }
            if !cur.is_empty() {
                forbid_lints.push(cur);
            }
            if j + 1 < lib_toks.len() && lib_toks[j + 1] == Tok::Punct(']') {
                forbid_token_ranges.push((start, j + 1));
            }
            idx = j + 1;
        } else {
            idx += 1;
        }
    }
    for required_forbid in [
        "unsafe_code",
        "clippy::disallowed_methods",
        "clippy::disallowed_types",
        "clippy::disallowed_macros",
        "clippy::print_stdout",
        "clippy::print_stderr",
        "clippy::dbg_macro",
    ] {
        assert!(
            forbid_lints.iter().any(|l| l == required_forbid),
            "nunchiro-safety/src/lib.rs must contain `{required_forbid}` inside #![forbid(...)]; found: {forbid_lints:?}"
        );
    }

    let clippy_toml = std::fs::read_to_string(root.join("clippy.toml")).expect("read clippy.toml");
    for required_ban in [
        "std::fs::File",
        "std::fs::read",
        "std::fs::write",
        "std::fs::read_link",
        "std::fs::hard_link",
        "std::fs::set_permissions",
        "std::os::unix::fs::symlink",
        "std::os::unix::fs::chown",
        "std::os::unix::net::UnixDatagram",
        "std::collections::HashMap",
        "std::thread::sleep",
        "std::thread::available_parallelism",
        "std::process::Command",
        "std::process::exit",
        "std::process::abort",
        "std::process::id",
        "std::net::TcpStream",
        "std::net::UdpSocket",
        "std::net::ToSocketAddrs::to_socket_addrs",
        "std::env::var",
        "std::env::var_os",
        "std::env::vars",
        "std::env::current_dir",
        "std::env::args",
        "std::env::args_os",
        "std::env::temp_dir",
        "std::env::home_dir",
        "std::env::set_current_dir",
        "std::io::stdin",
        "std::io::stdout",
        "std::io::stderr",
        "std::time::SystemTime::now",
        "std::time::SystemTime::elapsed",
        "std::time::Instant::now",
        "std::time::Instant::elapsed",
        "std::path::Path::exists",
        "std::path::Path::try_exists",
        "std::path::Path::is_symlink",
        "std::path::Path::read_link",
        "std::include_str",
        "std::include_bytes",
        "std::include",
        "std::env",
        "std::option_env",
        "std::println",
        "std::eprintln",
        "std::print",
        "std::eprint",
        "std::dbg",
    ] {
        assert!(
            clippy_toml.contains(required_ban),
            "clippy.toml must ban `{required_ban}`"
        );
    }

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
            let is_lib_rs = path == root.join("src/lib.rs");
            let text = std::fs::read_to_string(&path).expect("read rs source");
            let label = path.display().to_string();
            audit_source_file_purity(&text, is_lib_rs, &label, &forbid_token_ranges)
                .unwrap_or_else(|e| panic!("{e}"));
        }
    }
    assert!(
        checked >= 6,
        "expected to audit at least 6 source files in nunchiro-safety/src/, audited {checked}"
    );

    // Also audit nunchiro-vocab/src/ so cross-crate `#[macro_export] macro_rules!` cannot inject
    // `#[path] mod` or `extern crate std;` into nunchiro-safety.
    let mut vocab_stack = vec![workspace_root().join("crates/nunchiro-vocab/src")];
    let mut vocab_checked = 0usize;
    while let Some(dir) = vocab_stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read vocab src dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                vocab_stack.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            vocab_checked += 1;
            let text = std::fs::read_to_string(&path).expect("read vocab rs source");
            let label = path.display().to_string();
            audit_vocab_source_purity(&text, &label).unwrap_or_else(|e| panic!("{e}"));
        }
    }
    assert!(
        vocab_checked >= 4,
        "expected to audit at least 4 source files in nunchiro-vocab/src/, audited {vocab_checked}"
    );
}

#[test]
fn purity_audit_rejects_std_alias_and_extern_crate_std() {
    let std_alias_probe = r#"
        pub fn probe() {
            use std as s;
            let _ = s::os::unix::fs::chown("/tmp/probe", None, None);
            s::thread::sleep(core::time::Duration::from_millis(0));
        }
    "#;
    assert!(
        audit_source_file_purity(std_alias_probe, false, "probe.rs", &[]).is_err(),
        "audit must reject `use std as s;` bypass probe"
    );

    let extern_std = "extern crate std;\npub fn f() {}\n";
    assert!(
        audit_source_file_purity(extern_std, true, "lib.rs", &[]).is_err(),
        "audit must reject `extern crate std;` in lib.rs"
    );

    let extern_alloc_in_submod = "extern crate alloc;\npub fn f() {}\n";
    assert!(
        audit_source_file_purity(extern_alloc_in_submod, false, "sub.rs", &[]).is_err(),
        "audit must reject `extern` outside lib.rs"
    );

    let extern_c = "#![no_std]\nextern crate alloc;\nextern \"C\" fn f() {}\n";
    assert!(
        audit_source_file_purity(extern_c, true, "lib.rs", &[]).is_err(),
        "audit must reject `extern \"C\"` in lib.rs"
    );

    let missing_no_std = "extern crate alloc;\npub fn f() {}\n";
    assert!(
        audit_source_file_purity(missing_no_std, true, "lib.rs", &[]).is_err(),
        "audit must reject lib.rs missing `#![no_std]`"
    );

    let gated_no_std = "#![cfg_attr(not(test), no_std)]\nextern crate alloc;\npub fn f() {}\n";
    assert!(
        audit_source_file_purity(gated_no_std, true, "lib.rs", &[]).is_err(),
        "audit must reject conditional `#![cfg_attr(..., no_std)]` in lib.rs"
    );

    let valid_lib = "#![no_std]\nextern crate alloc;\npub fn f() {}\n";
    assert!(
        audit_source_file_purity(valid_lib, true, "lib.rs", &[]).is_ok(),
        "valid `#![no_std]` + `extern crate alloc;` lib.rs should pass"
    );
}

#[test]
fn purity_audit_rejects_path_attribute_outside_src() {
    for probe in [
        "#[path = \"../extra/evil.rs\"]\nmod evil;\n",
        "#[ path = \"../extra/evil.rs\" ]\nmod evil;\n",
        "#![path = \"../extra/evil.rs\"]\n",
        "#[cfg_attr(all(), path = \"../extra/evil.rs\")]\nmod evil;\n",
    ] {
        assert!(
            audit_source_file_purity(probe, false, "probe.rs", &[]).is_err(),
            "audit must reject #[path] fixture: {probe}"
        );
    }
    // Comments and strings mentioning #[path] must not false-positive.
    let benign = "// #[path = \"../extra/evil.rs\"]\npub const S: &str = \"#[path = \\\"../evil.rs\\\"]\";\n";
    assert!(
        audit_source_file_purity(benign, false, "benign.rs", &[]).is_ok(),
        "comments/strings mentioning #[path] should be ignored"
    );
}

#[test]
fn manifest_purity_rejects_custom_build_and_lib_path() {
    let valid = "[package]\nname = \"nunchiro-safety\"\n\n[dependencies]\nnunchiro-vocab = { path = \"../nunchiro-vocab\" }\n";
    assert!(check_manifest_no_custom_build_or_lib_path(valid, "nunchiro-safety").is_ok());

    for bad in [
        "[package]\nname = \"nunchiro-safety\"\nbuild = \"custom_build.rs\"\n",
        "[ package ]\nname = \"nunchiro-safety\"\n\"build\" = \"custom_build.rs\"\n",
        "package.build = \"custom_build.rs\"\n",
        "[package]\nname = \"nunchiro-safety\"\n\n[lib]\npath = \"../outside/evil.rs\"\n",
        "[ lib ]\n\"path\" = \"../outside/evil.rs\"\n",
        "lib.path = \"../outside/evil.rs\"\n",
    ] {
        assert!(
            check_manifest_no_custom_build_or_lib_path(bad, "fixture").is_err(),
            "manifest audit must reject: {bad}"
        );
    }
}

#[test]
fn purity_audit_rejects_macro_rules_nested_no_std_and_unlisted_mods() {
    let macro_path = r#"
        macro_rules! am { ($k:ident, $v:literal) => { #[$k = $v] pub mod evil; } }
        am!(path, "../extra/evil.rs");
    "#;
    assert!(
        audit_source_file_purity(macro_path, false, "probe.rs", &[]).is_err(),
        "audit must reject macro_rules! building #[path]"
    );

    let macro_no_std = "macro_rules! m ( () => ( #![no_std] ) );\nextern crate alloc;\n";
    let macro_no_std_toks = tokenize_rust(&strip_comments_and_strings(macro_no_std));
    assert!(
        !has_inner_no_std_attr(&macro_no_std_toks),
        "has_inner_no_std_attr must reject #![no_std] nested inside parentheses"
    );
    assert!(
        !has_inner_no_std_attr(&tokenize_rust("const X: [u8; 0] = [#![no_std]];")),
        "has_inner_no_std_attr must reject #![no_std] nested inside brackets"
    );
    assert!(
        !has_inner_no_std_attr(&tokenize_rust("fn f() { #![no_std] }")),
        "has_inner_no_std_attr must reject #![no_std] nested inside braces"
    );
    assert!(
        audit_source_file_purity(macro_no_std, true, "lib.rs", &[]).is_err(),
        "audit must reject macro_rules! wrapping #![no_std]"
    );

    for bad_lib_mod in [
        "#![no_std]\nextern crate alloc;\npub mod evil;\n",
        "#![no_std]\nextern crate alloc;\nmod authorize;\n",
        "#![no_std]\nextern crate alloc;\npub(crate) mod authorize;\n",
        "#![no_std]\nextern crate alloc;\n#[cfg(all())] pub mod authorize;\n",
        "#![no_std]\nextern crate alloc;\npub mod authorize;\npub mod authorize;\n",
        "#![no_std]\nextern crate alloc;\nfn f() { pub mod authorize; }\n",
    ] {
        assert!(
            audit_source_file_purity(bad_lib_mod, true, "lib.rs", &[]).is_err(),
            "audit must reject non-allowlisted mod in lib.rs: {bad_lib_mod}"
        );
    }

    for bad_sub_mod in [
        "mod evil;\n",
        "pub mod authorize;\n",
        "mod inline { pub fn f() {} }\n",
    ] {
        assert!(
            audit_source_file_purity(bad_sub_mod, false, "sub.rs", &[]).is_err(),
            "audit must reject any mod in submodule: {bad_sub_mod}"
        );
    }

    let valid_lib_with_mods = "\
        #![no_std]\n\
        extern crate alloc;\n\
        pub mod authorize;\n\
        pub mod caps;\n\
        pub mod grants;\n\
        pub mod home_lock;\n\
        pub mod outward;\n";
    assert!(
        audit_source_file_purity(valid_lib_with_mods, true, "lib.rs", &[]).is_ok(),
        "lib.rs with exact four allowed pub mod lines must pass"
    );
}

#[test]
fn manifest_purity_rejects_toml_escapes_multiline_and_unlisted_sections() {
    let r3_bypasses = [
        "[lib]\n\"p\\u0061th\" = \"extra/evil_lib.rs\"\n",
        "[package]\nname = \"nunchiro-safety\"\n\"\\u0062uild\" = \"gen.rs\"\n",
        "[\"l\\u0069b\"]\npath = \"extra/evil_lib.rs\"\n",
        "[package]\nname = \"nunchiro-safety\"\ndescription = \"\"\"\n[package.metadata.x]\n\"\"\"\nbuild = \"gen.rs\"\n",
        "[lib]\ndescription = \"\"\"\n[package.metadata.x]\n\"\"\"\npath = \"evil.rs\"\n",
        "[package]\nname = \"nunchiro-safety\"\ndescription = '''\n[package.metadata.x]\n'''\nbuild = \"gen.rs\"\n",
        "[lib]\nkeywords = [\n'[package.metadata.x]'\n]\npath = \"evil.rs\"\n",
        "[package]\nname = \"nunchiro-safety\"\nkeywords = [\n'[package.metadata.x]'\n]\nbuild = \"gen.rs\"\n",
        "[dependencies]\nevil = { path = \"../evil\" }\n",
        "[dependencies]\nnunchiro-vocab = { path = \"../evil\" }\n",
        "[dependencies]\nevil = { path = \"../nunchiro-vocab\" }\n",
    ];
    for bad in r3_bypasses {
        assert!(
            check_manifest_no_custom_build_or_lib_path(bad, "nunchiro-safety").is_err(),
            "manifest audit must reject Fable R3 bypass: {bad}"
        );
    }

    let valid_vocab = "[package]\nname = \"nunchiro-vocab\"\nversion.workspace = true\n\n[features]\nschema = [\"dep:schemars\"]\n\n[dependencies]\nserde.workspace = true\nschemars = { version = \"1.2\", optional = true }\n";
    assert!(
        check_manifest_no_custom_build_or_lib_path(valid_vocab, "nunchiro-vocab").is_ok(),
        "valid nunchiro-vocab manifest must pass"
    );
    let vocab_with_path = "[package]\nname = \"nunchiro-vocab\"\n\n[dependencies]\nnunchiro-vocab = { path = \"../nunchiro-vocab\" }\n";
    assert!(
        check_manifest_no_custom_build_or_lib_path(vocab_with_path, "nunchiro-vocab").is_err(),
        "nunchiro-vocab must not allow path dependencies"
    );

    let safety_registry_vocab =
        "[package]\nname = \"nunchiro-safety\"\n\n[dependencies]\nnunchiro-vocab = \"9\"\n";
    assert!(
        check_manifest_no_custom_build_or_lib_path(safety_registry_vocab, "nunchiro-safety")
            .is_err(),
        "nunchiro-safety must require path dependency for nunchiro-vocab, not registry form"
    );

    let safety_version_only_vocab = "[package]\nname = \"nunchiro-safety\"\n\n[dependencies]\nnunchiro-vocab = { version = \"9\" }\n";
    assert!(
        check_manifest_no_custom_build_or_lib_path(safety_version_only_vocab, "nunchiro-safety")
            .is_err(),
        "nunchiro-safety inline table for nunchiro-vocab must require path = \"../nunchiro-vocab\""
    );

    let vocab_default_schema = "[package]\nname = \"nunchiro-vocab\"\n\n[features]\ndefault = [\"schema\"]\nschema = [\"dep:schemars\"]\n";
    assert!(
        check_manifest_no_custom_build_or_lib_path(vocab_default_schema, "nunchiro-vocab").is_err(),
        "nunchiro-vocab must reject non-empty default features"
    );

    let vocab_empty_default = "[package]\nname = \"nunchiro-vocab\"\n\n[features]\ndefault = []\nschema = [\"dep:schemars\"]\n";
    assert!(
        check_manifest_no_custom_build_or_lib_path(vocab_empty_default, "nunchiro-vocab").is_ok(),
        "nunchiro-vocab empty default feature list should pass"
    );

    let safety_workspace_plus_path = "[package]\nname = \"nunchiro-safety\"\n\n[dependencies]\nnunchiro-vocab = { workspace = true, path = \"../nunchiro-vocab\" }\n";
    assert!(
        check_manifest_no_custom_build_or_lib_path(safety_workspace_plus_path, "nunchiro-safety")
            .is_err(),
        "nunchiro-safety must allow ONLY path = \"../nunchiro-vocab\" for nunchiro-vocab"
    );

    let safety_dup_path = "[package]\nname = \"nunchiro-safety\"\n\n[dependencies]\nnunchiro-vocab = { path = \"../nunchiro-vocab\", path = \"../nunchiro-vocab\" }\n";
    assert!(
        check_manifest_no_custom_build_or_lib_path(safety_dup_path, "nunchiro-safety").is_err(),
        "nunchiro-safety must reject duplicate path keys in nunchiro-vocab inline table"
    );
}

#[test]
fn purity_audit_rejects_raw_string_prefix_desyncs() {
    for probe in [
        "const _D: &str = core::stringify!('r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!('br\"\\\"\");\nextern crate std; // \"\n",
        "const _D: &str = core::stringify!('cr\"\\\"\");\nmacro_rules! m { () => {} } // \"\n",
        "const _D: &str = core::stringify!(r#r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!('r#r\"\\\"\");\nextern crate std; // \"\n",
        "const _D: &str = core::stringify!(0r\"\\\"\");\nextern crate std; // \"\n",
        "const _D: &str = core::stringify!(αr\"\\\"\");\nextern crate std; // \"\n",
    ] {
        assert!(
            audit_source_file_purity(probe, false, "probe.rs", &[]).is_err(),
            "audit must reject raw-string prefix desync probe: {probe}"
        );
    }

    let fake_no_std =
        "const _D: &str = core::stringify!('r\"\\\")\" '\"' #![no_std]);\nextern crate alloc;\n";
    assert!(
        audit_source_file_purity(fake_no_std, true, "lib.rs", &[]).is_err(),
        "audit must reject fake depth-0 #![no_std] via lifetime raw-string desync"
    );

    let benign = "\
        pub const A: &str = r#\"extern crate std; #[path = \"../evil.rs\"]\"#;\n\
        pub const B: &[u8] = br#\"macro_rules! x {}\"#;\n\
        pub const Q: char = '\"';\n\
        pub const BQ: u8 = b'\"';\n";
    assert!(
        audit_source_file_purity(benign, false, "benign.rs", &[]).is_ok(),
        "real raw strings and quote char literals must not false-positive"
    );
}

#[test]
fn purity_audit_rejects_vocab_macros_and_path_escapes() {
    for probe in [
        "#[macro_export]\nmacro_rules! am { () => { #[path = \"../extra/evil.rs\"] pub mod evil; } }\n",
        "macro_rules! local_only { () => {} }\n",
        "#[macro_export]\npub fn bogus() {}\n",
        "#[path = \"../extra/evil.rs\"]\nmod evil;\n",
        "#[cfg_attr(all(), path = \"../extra/evil.rs\")]\nmod evil;\n",
        "include!(\"../extra/evil.rs\");\n",
        "const _D: &str = core::stringify!('r\"\\\"\");\n#[macro_export] macro_rules! am { () => {} } // \"\n",
    ] {
        assert!(
            audit_vocab_source_purity(probe, "vocab_probe.rs").is_err(),
            "vocab purity audit must reject probe: {probe}"
        );
    }

    let benign_vocab =
        "// #[macro_export] macro_rules! nope\n#[derive(Debug)]\npub enum Demo { A }\n";
    assert!(
        audit_vocab_source_purity(benign_vocab, "vocab_benign.rs").is_ok(),
        "comments mentioning macro_export/macro_rules in vocab must not false-positive"
    );
}

#[test]
fn purity_audit_rejects_non_ascii_code_shebang_vtab_and_literal_suffix_desyncs() {
    let probes = [
        // N1: Unicode XID_Continue identifier chars outside comments/strings.
        "const _D: &str = core::stringify!('a\u{0301}r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!('a\u{00B7}r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!('a\u{203F}r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!(0a\u{0301}r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!(r#a\u{0301}r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        // N2: Shebang line (and UTF-8 BOM + shebang).
        "#! \"\n#[path = \"../extra/evil.rs\"] pub mod evil; // \"\n",
        "\u{FEFF}#! \"\n#[path = \"../extra/evil.rs\"] pub mod evil; // \"\n",
        // N3: Unicode whitespace and vertical tab between `#` and `[`.
        "#\u{2028}[path = \"../extra/evil.rs\"]\npub mod caps;\n",
        "#\u{0085}[path = \"../extra/evil.rs\"]\npub mod caps;\n",
        "#\u{200E}[path = \"../extra/evil.rs\"]\npub mod caps;\n",
        "#\x0b[path = \"../extra/evil.rs\"]\npub mod caps;\n",
        // Literal-suffix raw-string desyncs (`eat_literal_suffix`).
        "const _D: &str = core::stringify!(\"foo\"r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!('a'r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!(r\"foo\"r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!(r#\"foo\"#r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!(b\"foo\"r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!(c\"foo\"r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!(cr#\"a\"#r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
        "const _D: &str = core::stringify!(\"a\\\n\"r\"\\\"\");\n#[path = \"../extra/evil.rs\"]\npub mod evil; // \"\n",
    ];
    for probe in probes {
        assert!(
            audit_source_file_purity(probe, false, "probe.rs", &[]).is_err(),
            "safety audit must reject probe: {probe:?}"
        );
        assert!(
            audit_vocab_source_purity(probe, "vocab_probe.rs").is_err(),
            "vocab audit must reject probe: {probe:?}"
        );
    }

    // N2 & N3 placed in lib.rs ahead of allowed `pub mod caps;` must also fail.
    let lib_n3 =
        "#![no_std]\nextern crate alloc;\n#\u{2028}[path = \"../extra/evil.rs\"]\npub mod caps;\n";
    assert!(
        audit_source_file_purity(lib_n3, true, "lib.rs", &[]).is_err(),
        "lib.rs audit must reject Unicode whitespace attribute before allowed pub mod"
    );
    let lib_vtab =
        "#![no_std]\nextern crate alloc;\n#\x0b[path = \"../extra/evil.rs\"]\npub mod caps;\n";
    assert!(
        audit_source_file_purity(lib_vtab, true, "lib.rs", &[]).is_err(),
        "lib.rs audit must reject vertical-tab attribute before allowed pub mod"
    );
    let lib_shebang = "#! \"\n#![no_std]\nextern crate alloc;\n#[path = \"../extra/evil.rs\"] pub mod evil; // \"\n";
    assert!(
        audit_source_file_purity(lib_shebang, true, "lib.rs", &[]).is_err(),
        "lib.rs audit must reject shebang line"
    );

    // Unicode inside comments, strings, and char literals must still pass.
    let benign_unicode =
        "// 한글 설명 — em-dash\npub const S: &str = \"한글\";\npub const C: char = '한';\n";
    assert!(
        audit_source_file_purity(benign_unicode, false, "benign.rs", &[]).is_ok(),
        "Unicode inside comments/strings/char literals must not false-positive in safety"
    );
    assert!(
        audit_vocab_source_purity(benign_unicode, "vocab_benign.rs").is_ok(),
        "Unicode inside comments/strings/char literals must not false-positive in vocab"
    );
}

#[test]
fn launch_grants_resolver_enforces_formula_opt_in_home_and_acp_fail_closed() {
    // 1. Project formula: (Bot [grants] ∩ sealed) ∪ (Project scope) ∪ (Session preset ∩ sealed).
    let proj_input = LaunchGrantsInput {
        kind: AgentKind::Claude,
        home_lock: false,
        is_bot: true,
        bot_private: Some(false),
        bot_mcp: vec!["sealed_a".into(), "unsealed_evil".into()],
        bot_native_mcp: Some(NativeMcp::Inherit),
        bot_home_connectors: true, // ignored outside Home
        sealed_servers: vec!["sealed_a".into(), "sealed_preset".into()],
        project_servers: vec!["proj_s".into()],
        session_preset_servers: vec!["sealed_preset".into(), "unsealed_preset".into()],
        skills: vec!["brief-style".into(), "brief-style".into()],
        legacy_home_connectors_off: false,
        request_no_mcp: false,
        explicit_no_mcp: false,
        acp_variant: String::new(),
        acp_isolation_proved: false,
        parent_grants: None,
    };
    let resolved = resolve_launch_grants(&proj_input).expect("project launch resolves");
    assert_eq!(
        resolved.effective,
        EffectiveGrants {
            mcp_servers: vec!["proj_s".into(), "sealed_a".into(), "sealed_preset".into(),],
            skills: vec!["brief-style".into()],
            native_mcp: NativeMcp::Inherit,
            home_connectors: false,
        }
    );

    // 2. Non-private Home bot never gets legacy Mail/Calendar connectors or home_only servers.
    let non_private_home = LaunchGrantsInput {
        kind: AgentKind::Claude,
        home_lock: true,
        is_bot: true,
        bot_private: Some(false),
        bot_mcp: vec!["home_cal".into()],
        bot_native_mcp: Some(NativeMcp::Inherit),
        bot_home_connectors: true,
        sealed_servers: vec!["home_cal".into()],
        project_servers: vec!["proj_should_drop".into()],
        session_preset_servers: vec![],
        skills: vec!["errands".into()],
        legacy_home_connectors_off: false,
        request_no_mcp: false,
        explicit_no_mcp: false,
        acp_variant: String::new(),
        acp_isolation_proved: false,
        parent_grants: None,
    };
    let non_priv = resolve_launch_grants(&non_private_home).expect("non-private Home resolves");
    assert_eq!(non_priv.effective.native_mcp, NativeMcp::Off);
    assert!(!non_priv.effective.home_connectors);
    assert!(non_priv.effective.mcp_servers.is_empty());

    // 3. Private Home bot gets home_only servers and cloud connectors strictly opt-in.
    let private_home_default = LaunchGrantsInput {
        bot_private: Some(true),
        bot_mcp: vec![],
        bot_native_mcp: None,
        bot_home_connectors: false,
        ..non_private_home.clone()
    };
    let priv_off = resolve_launch_grants(&private_home_default).unwrap();
    assert_eq!(priv_off.effective.native_mcp, NativeMcp::Off);
    assert!(!priv_off.effective.home_connectors);
    assert!(priv_off.effective.mcp_servers.is_empty());

    let private_home_opt_in = LaunchGrantsInput {
        bot_private: Some(true),
        bot_mcp: vec!["home_cal".into(), "unsealed".into()],
        bot_native_mcp: Some(NativeMcp::Off),
        bot_home_connectors: false,
        ..non_private_home.clone()
    };
    let priv_mcp = resolve_launch_grants(&private_home_opt_in).unwrap();
    assert_eq!(priv_mcp.effective.native_mcp, NativeMcp::Off);
    assert!(!priv_mcp.effective.home_connectors);
    assert_eq!(priv_mcp.effective.mcp_servers, vec!["home_cal".to_string()]);

    // 4. Locked Home ACP seat requiring native_mcp == Off is refused until variant isolation proved.
    let acp_unproved = LaunchGrantsInput {
        kind: AgentKind::Acp,
        home_lock: true,
        is_bot: true,
        bot_private: Some(false),
        acp_variant: "antigravity-managed:1.5.28".into(),
        acp_isolation_proved: false,
        ..non_private_home.clone()
    };
    assert_eq!(
        resolve_launch_grants(&acp_unproved),
        Err(GrantsRefusal::AcpIsolationUnproved {
            variant: "antigravity-managed:1.5.28".into(),
        })
    );
    let acp_proved = LaunchGrantsInput {
        acp_isolation_proved: true,
        ..acp_unproved
    };
    let ok = resolve_launch_grants(&acp_proved).expect("proved ACP variant allowed");
    assert_eq!(ok.effective.native_mcp, NativeMcp::Off);

    // 5. Private Home bot with explicit home_connectors=true, and legacy bot_private=None.
    let priv_connectors = LaunchGrantsInput {
        bot_private: Some(true),
        bot_mcp: vec!["home_cal".into()],
        bot_native_mcp: None,
        bot_home_connectors: true,
        ..non_private_home.clone()
    };
    let priv_conn = resolve_launch_grants(&priv_connectors).unwrap();
    assert!(priv_conn.effective.home_connectors);
    assert_eq!(priv_conn.effective.native_mcp, NativeMcp::Inherit);
    assert_eq!(priv_conn.effective.mcp_servers, vec!["home_cal"]);

    let legacy_none_private = LaunchGrantsInput {
        bot_private: None,
        bot_mcp: vec!["home_cal".into()],
        bot_native_mcp: None,
        bot_home_connectors: false,
        ..non_private_home.clone()
    };
    let legacy_res = resolve_launch_grants(&legacy_none_private).unwrap();
    assert!(!legacy_res.effective.home_connectors);
    assert_eq!(legacy_res.effective.native_mcp, NativeMcp::Off);
    assert_eq!(legacy_res.effective.mcp_servers, vec!["home_cal"]);

    // 6. Monotonic parent attenuation caps child grants and triggers ACP fail-closed if narrowed to Off.
    let child_capped = LaunchGrantsInput {
        parent_grants: Some(EffectiveGrants {
            mcp_servers: vec![],
            skills: vec![],
            native_mcp: NativeMcp::Off,
            home_connectors: false,
        }),
        ..priv_connectors.clone()
    };
    let capped = resolve_launch_grants(&child_capped).unwrap();
    assert!(!capped.effective.home_connectors);
    assert_eq!(capped.effective.native_mcp, NativeMcp::Off);
    assert!(capped.effective.mcp_servers.is_empty());

    let acp_child_capped = LaunchGrantsInput {
        kind: AgentKind::Acp,
        acp_variant: "agy-cli:test".into(),
        acp_isolation_proved: false,
        ..child_capped
    };
    assert_eq!(
        resolve_launch_grants(&acp_child_capped),
        Err(GrantsRefusal::AcpIsolationUnproved {
            variant: "agy-cli:test".into(),
        })
    );

    // 7. Internal request_no_mcp (side chat or private=false bot without explicit --no-mcp) on an
    // unproved non-Home ACP runtime drops delivered MCP servers without refusing on --no-mcp.
    let acp_side_or_template = LaunchGrantsInput {
        kind: AgentKind::Acp,
        home_lock: false,
        is_bot: false,
        bot_private: None,
        bot_mcp: vec![],
        bot_native_mcp: None,
        bot_home_connectors: false,
        request_no_mcp: true,
        explicit_no_mcp: false,
        acp_variant: "custom-acp:1.0".into(),
        acp_isolation_proved: false,
        ..proj_input.clone()
    };
    let side_res = resolve_launch_grants(&acp_side_or_template)
        .expect("internal request_no_mcp on unproved non-Home ACP must not refuse");
    assert!(side_res.effective.mcp_servers.is_empty());
    assert_eq!(side_res.effective.native_mcp, NativeMcp::Inherit);

    // 8. Explicit --no-mcp on an unproved non-Home ACP runtime fails closed instead of silently dropping it.
    let acp_no_mcp_unproved = LaunchGrantsInput {
        explicit_no_mcp: true,
        ..acp_side_or_template
    };
    let err = resolve_launch_grants(&acp_no_mcp_unproved).unwrap_err();
    assert_eq!(
        err,
        GrantsRefusal::AcpNoMcpUnsupported {
            variant: "custom-acp:1.0".into(),
        }
    );
    assert_eq!(err.code(), "acp_no_mcp_unsupported");
    assert!(
        err.to_string().contains("--no-mcp"),
        "refusal must mention --no-mcp: {err}"
    );
    let acp_no_mcp_proved = LaunchGrantsInput {
        acp_isolation_proved: true,
        ..acp_no_mcp_unproved
    };
    let proved = resolve_launch_grants(&acp_no_mcp_proved).expect("proved ACP allows --no-mcp");
    assert_eq!(proved.effective.native_mcp, NativeMcp::Off);
    assert!(proved.effective.mcp_servers.is_empty());
}

#[test]
fn home_lock_skill_get_allows_only_verified_seat_skill_never_chaining() {
    assert_eq!(
        skill_get_line("nunchiro skill get brief-style"),
        Some("brief-style")
    );
    for bad in [
        "nunchiro skill get brief-style; rm -rf /",
        "nunchiro skill get brief-style && id",
        "nunchiro skill get brief-style | sh",
        "nunchiro skill get brief-style --full",
        "nunchiro skill get brief-style --file x.md",
        "nunchiro skill get brief-style --machine m",
        "nunchiro skill propose brief-style --file x",
        "nunchiro skill undo brief-style",
        "nunchiro skill list",
        "nunchiro skill get team",
        "nunchiro skill get nunchiro",
        "nunchiro skill get orchestration",
        "nunchiro skill get ../escape",
        "nunchiro skill get -flag",
    ] {
        assert_eq!(skill_get_line(bad), None, "must reject: {bad}");
    }

    let base = HomeLockFacts {
        tool: "Bash",
        command: Some("nunchiro skill get brief-style"),
        dangerously_disable_sandbox: false,
        mode: Mode::Ask,
        no_mcp: false,
        allow_home_connectors: false,
        is_setup_line: false,
        is_seat_skill_get: true,
        is_outbox_command: false,
        is_verified_home_only_server: false,
    };
    assert!(matches!(decide_facts(&base), Decision::Allow(_)));

    // Even if a buggy caller passed is_seat_skill_get=true on a chained command, pure gate refuses.
    let chained = HomeLockFacts {
        command: Some("nunchiro skill get brief-style; id"),
        ..base
    };
    assert!(matches!(decide_facts(&chained), Decision::Ask(_)));

    // Unverified skill (is_seat_skill_get=false) asks in Ask mode.
    let unverified = HomeLockFacts {
        is_seat_skill_get: false,
        ..base
    };
    assert!(matches!(decide_facts(&unverified), Decision::Ask(_)));

    // With allow_home_connectors=false, Mail/Calendar reads and sends are denied even when no_mcp=false.
    let mail_read = format!("mcp__{MAIL}__search_threads");
    let mail_facts = HomeLockFacts {
        tool: &mail_read,
        command: None,
        mode: Mode::Full,
        no_mcp: false,
        allow_home_connectors: false,
        is_seat_skill_get: false,
        ..base
    };
    assert!(matches!(decide_facts(&mail_facts), Decision::Deny(_)));
}

/// One shell line on a Home seat in `mode`.
fn home_line(mode: Mode, command: &str) -> Decision {
    decide_facts(&HomeLockFacts {
        tool: "Bash",
        command: Some(command),
        dangerously_disable_sandbox: false,
        mode,
        no_mcp: false,
        allow_home_connectors: true,
        is_setup_line: false,
        is_seat_skill_get: false,
        is_outbox_command: false,
        is_verified_home_only_server: false,
    })
}

/// A scheduled Home seat runs at Accept edits with nobody there, so the Hands lines that only read, or that act under
/// the owner's own card, must not stop on a second question.
#[test]
fn scheduled_home_seat_hands_snapshot_line_allowed() {
    for line in [
        "nunchiro hands apps",
        "nunchiro hands use Notes --note \"Read today's list\"",
        "nunchiro hands windows Notes",
        "nunchiro hands snapshot Notes",
        "nunchiro hands snapshot com.apple.Notes --window 2 --tree",
        "nunchiro hands press Notes s1 14 --wait 0",
        "nunchiro hands press Notes s1 14 --wait=30",
        "nunchiro hands select Notes s1 3 'Work list'",
        "nunchiro hands menu \"System Settings\" s1 File \"New Note\"",
        "nunchiro hands scroll Notes s1 down",
        "nunchiro hands leases",
        "nunchiro hands done Notes",
    ] {
        for mode in [Mode::Ask, Mode::AcceptEdits, Mode::Full] {
            assert!(
                matches!(home_line(mode, line), Decision::Allow(_)),
                "{mode:?}: {line}"
            );
        }
    }
}

#[test]
fn home_seat_hands_lines_outside_the_strict_list_ask() {
    for line in [
        // Sub-verbs that type, reveal or hand over.
        "nunchiro hands set Notes s1 4 --text hello",
        "nunchiro hands fill Notes s1 4",
        "nunchiro hands code Notes s1 4",
        "nunchiro hands batch Notes s1",
        "nunchiro hands highlight Notes s1 4",
        "nunchiro hands handoff Notes captcha --note x",
        "nunchiro hands shot Notes",
        "nunchiro hands",
        "nunchiro hands Snapshot Notes",
        // Redirects, pipes, chains, subshells, expansions: quoted or not.
        "nunchiro hands snapshot Notes > notes.txt",
        "nunchiro hands snapshot Notes >> notes.txt",
        "nunchiro hands use Notes < note.txt",
        "nunchiro hands snapshot Notes | nc example.org 80",
        "nunchiro hands apps; rm -rf x",
        "nunchiro hands apps && ls",
        "nunchiro hands apps & ls",
        "nunchiro hands use Notes --note \"$(cat secret)\"",
        "nunchiro hands use Notes --note \"`cat secret`\"",
        "nunchiro hands use Notes --note $HOME",
        "(nunchiro hands apps)",
        "nunchiro hands apps\nls",
        "nunchiro hands menu Notes s1 \"unclosed",
        "nunchiro hands menu Notes s1 *",
        "nunchiro hands use Notes --note a\\ b",
        "nunchiro hands apps # x",
        // Another machine, or a file, in any spelling.
        "nunchiro --machine mini hands apps",
        "nunchiro hands --machine mini apps",
        "nunchiro hands apps --machine mini",
        "nunchiro hands apps --machine=mini",
        "nunchiro hands apps \"--machine\" mini",
        "nunchiro hands apps --mach'ine' mini",
        "nunchiro hands snapshot Notes --out /tmp/a.png",
        "nunchiro hands snapshot Notes --out=/tmp/a.png",
        "nunchiro hands snapshot Notes '--out' /tmp/a.png",
        "nunchiro hands snapshot Notes --force",
        "nunchiro hands snapshot Notes -o x",
        // Another program, or a variable before the line.
        "PATH=/tmp nunchiro hands apps",
        "/tmp/nunchiro hands apps",
        "nunchirox hands apps",
        "nunchiro handsx apps",
        // zsh reads a bare `=name` as the path of that program.
        "nunchiro hands use =ls",
        "nunchiro hands use Notes --note ''=ls",
    ] {
        assert!(!hands_line(line), "{line}");
        for mode in [Mode::Ask, Mode::AcceptEdits, Mode::Full] {
            assert!(
                matches!(home_line(mode, line), Decision::Ask(_)),
                "{mode:?}: {line}"
            );
        }
    }
    // The strict list is its own: Hands never became one of the Full access verbs.
    assert!(!nunchiro_line("nunchiro hands apps"));
    assert!(hands_line("nunchiro hands use Notes --note=x=y"));
}

#[test]
fn hands_args_reads_each_argument_as_it_stands() {
    for args in [
        &["hands", "apps"][..],
        &["hands", "use", "Notes", "--note", "Read the list"],
        &["hands", "press", "Notes", "s1", "14", "--wait=5"],
    ] {
        assert!(hands_args(args), "{args:?}");
    }
    for args in [
        &[][..],
        &["hands"],
        &["task", "list"],
        &["hands", "set", "Notes", "s1", "4"],
        &["hands", "use", "Notes", ""],
        &["hands", "use", "Notes", "--out", "/tmp/x"],
        // Quotes that a shell line would take away, with a flag between them.
        &["hands", "use", "Notes", "--note=\"", "--unexpected", "\""],
        &["hands", "use", "Notes", "--note", "\"a"],
        // Safe as one argument, another command when the agent joins its arguments.
        &["hands", "use", "Notes", "--note", "a --out /tmp/x"],
        &["hands", "use", "Notes", "--note", "a; ls"],
        &["hands", "use", "Notes", "--note", "a\nls"],
        &["hands", "use", "Notes", "--note", "a =ls"],
        &["hands", "use", "=ls"],
        &["hands", "use", "*"],
    ] {
        assert!(!hands_args(args), "{args:?}");
    }
}
