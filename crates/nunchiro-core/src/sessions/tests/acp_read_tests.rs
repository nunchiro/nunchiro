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
    };
    let Ok(Reply::Started { session }) = core.start_failed(&start, "acp agent gone".into()) else {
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
        },
        Request::AgentRead {
            id: session.id,
            source: "transcript".into(),
            lines: 10,
        },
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
