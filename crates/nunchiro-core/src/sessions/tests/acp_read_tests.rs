//! `agent read` of an ACP seat: its chat lives in the core, so no read of it goes the JSONL transcript way.
use super::*;

#[test]
fn forwarded_acp_transcript_read_skips_jsonl_plan() {
    let home = scratch("acp-read-forwarded");
    let home = fs::canonicalize(&home).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let start = StartSession {
        account: None,
        kind: AgentKind::Acp,
        project: home.clone(),
        worktree: false,
        label: String::new(),
        args: vec!["gone".into()],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    };
    let Ok(Reply::Started { session, .. }) =
        core.start_failed_at(&start, None, true, "acp agent gone".into())
    else {
        panic!("no failed row")
    };
    // The forwarded caller started it: the read passes its grant check.
    core.grants
        .parents
        .insert(session.id.clone(), "remote-lead".into());
    let registry = std::sync::Mutex::new(core);
    let read = crate::machines::forwarded(
        &registry,
        &home,
        crate::machines::Caller {
            id: "remote-lead".into(),
            project: home.clone(),
            permission_answers: false,
            after_reading: None,
            access: None,
        },
        Request::Session(crate::api::SessionReq::AgentRead {
            id: session.id,
            source: "transcript".into(),
            lines: 10,
        }),
        &std::sync::atomic::AtomicBool::new(false),
        None,
    );
    // Not the JSONL plan's "transcript source unavailable": the ACP chat path answered.
    assert_eq!(
        read.unwrap_err(),
        "ACP chat is not kept after the agent ended"
    );
    drop(registry);
    let _ = fs::remove_dir_all(home);
}

/// A forwarded caller's read of a live ACP seat it started: both sources return the chat, and a read of a marked seat
/// marks the remote caller, as `handle_agent` marks a local reader.
#[test]
fn forwarded_read_of_live_acp_seat_returns_chat_and_marks_remote_caller() {
    let dir = scratch("acp-read-forwarded-live");
    let (home, project) = (dir.join("home"), dir.join("project"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake_agent.py");
    let entry = format!(
        "[[agent]]\nname = \"fake\"\ncommand = \"/usr/bin/python3\"\nargs = [{:?}, {:?}]\n",
        fixture.display().to_string(),
        dir.join("agent.log").display().to_string()
    );
    fs::write(home.join("agents.toml"), entry).unwrap();
    let view = crate::approval::agent_status(&home, "fake").unwrap();
    crate::approval::grant_agent(&home, "fake", &view.hash).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let start = StartSession {
        account: None,
        kind: AgentKind::Acp,
        project: project.clone(),
        worktree: false,
        label: String::new(),
        args: vec!["fake".into()],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    };
    let launch = core.launch(start).owner_start().prepare().unwrap();
    let seat = core.start(&launch).unwrap();
    let prompt = Request::Session(crate::api::SessionReq::AgentPrompt {
        id: seat.id.clone(),
        text: "say:from the mail".into(),
    });
    core.handle(prompt).unwrap();
    super::wait_for("the reply's turn end", &mut || {
        core.handle(Request::Session(crate::api::SessionReq::List))
            .unwrap();
        core.flush_delivery().unwrap();
        core.queue.attention(&seat.id).completion_seq >= 1
    });
    crate::team::mark_outside(&home, &seat.id, crate::team::Source::Mail).unwrap();
    core.grants
        .parents
        .insert(seat.id.clone(), "remote-lead".into());
    let registry = std::sync::Mutex::new(core);
    let remote = ["remote-lead".to_string()];
    assert_eq!(crate::team::outside(&home, &remote), None);
    for source in ["screen", "transcript"] {
        let read = crate::machines::forwarded(
            &registry,
            &home,
            crate::machines::Caller {
                id: "remote-lead".into(),
                project: project.clone(),
                permission_answers: false,
                after_reading: None,
                access: None,
            },
            Request::Session(crate::api::SessionReq::AgentRead {
                id: seat.id.clone(),
                source: source.into(),
                lines: 50,
            }),
            &std::sync::atomic::AtomicBool::new(false),
            None,
        );
        let Ok(Reply::Text { text }) = read else {
            panic!("{source}: {read:?}")
        };
        assert!(text.contains("from the mail"), "{source}: {text}");
        assert_eq!(
            crate::team::outside(&home, &remote),
            Some(crate::team::Source::Mail),
            "{source}"
        );
    }
    let mut core = registry.into_inner().unwrap();
    let _ = core.close(&seat.id, true, true);
    drop(core);
    let _ = fs::remove_dir_all(dir);
}
