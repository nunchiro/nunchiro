//! After outside content only the owner says yes: an agent's yes to a permission is refused (for what the asking
//! session read and for what the answering one read), its deny still answers, the card adds no rule, and an ACP seat's
//! permission answers stop.
use super::*;
use crate::team::Source;

/// A safe Bash request through the hook, with Claude's session suggestion (so "Allow for this session" is offered).
fn ask(f: &mut Flood) -> String {
    f.core
        .handle(Request::Hook {
            id: f.id.clone(),
            event: "PermissionRequest".into(),
            payload: serde_json::json!({"tool_name":"Bash","tool_input":{"command":"ls"},
                "nunchiro_event_id": "e1",
                "permission_suggestions":[{"type":"addRules","behavior":"allow","destination":"session",
                    "rules":[{"toolName":"Bash","ruleContent":"ls"}]}]}),
        })
        .unwrap();
    // As the server does while the hook waits for its answer and a window is connected.
    f.core.queue.connect(queue::now_ms());
    assert!(f.core.queue.begin_hook("e1", queue::now_ms()));
    pending_ids(f).remove(0)
}
/// A Claude session whose tool calls reach the core, to answer from.
fn answerer(f: &mut Flood, launches: &mut Vec<Launch>) -> crate::grants::Caller {
    let caller = spawn(&mut f.core, launches, None);
    f.core.entries.get_mut(&caller.id).unwrap().meta.kind = AgentKind::Claude;
    caller
}
/// The card as the window reads it: (after reading, the "don't ask again" offer, the projection's taint).
fn shown(f: &mut Flood) -> (Option<Source>, Option<String>, Option<Source>) {
    let Ok(Reply::Snapshot { sessions, asks, .. }) = f.core.handle(Request::List) else {
        panic!("no snapshot")
    };
    let item = sessions.iter().find(|s| s.id == f.id).unwrap().pending[0].clone();
    let view = asks.iter().find(|v| v.id == item.id).unwrap();
    (item.after_reading, item.allow_always, view.taint)
}

#[test]
fn after_outside_content_only_the_owner_allows() {
    let mut f = unobserved("taint-answer", PROMPT.as_bytes());
    let mut launches = vec![];
    let (lead, other) = (
        answerer(&mut f, &mut launches),
        answerer(&mut f, &mut launches),
    );
    let project = f.core.entries[&f.id].meta.project.clone();
    f.core
        .handle(Request::PermissionAnswers { project, on: true })
        .unwrap();
    let item = ask(&mut f);
    let answer = |answer| Request::Answer {
        item: item.clone(),
        answer,
        confirmed: true,
    };
    let (yes, no) = (
        answer(queue::Answer::AllowOnce),
        answer(queue::Answer::Deny),
    );
    let refused = Err(crate::grants::AFTER_READING.to_string());
    // Nothing read yet: the agent's yes and the session rule are both there.
    assert_eq!(f.core.check_agent(&lead, &yes), Ok(()));
    let (after, always, taint) = shown(&mut f);
    assert_eq!((after, taint), (None, None));
    assert!(always.is_some(), "the safe request offers a session rule");
    // The answering session read the web: its yes would carry it.
    crate::team::mark_outside(&f.core.home, &lead.id, Source::Web).unwrap();
    assert_eq!(f.core.check_agent(&lead, &yes), refused);
    assert_eq!(f.core.check_agent(&lead, &no), Ok(()));
    assert_eq!(f.core.check_agent(&other, &yes), Ok(()));
    // The asking session read mail: no agent says yes, the card says so calmly and adds no rule.
    crate::team::mark_outside(&f.core.home, &f.id, Source::Mail).unwrap();
    assert_eq!(f.core.check_agent(&other, &yes), refused);
    assert_eq!(f.core.check_agent(&other, &no), Ok(()));
    assert_eq!(
        shown(&mut f),
        (Some(Source::Mail), None, Some(Source::Mail))
    );
    assert!(f.core.handle(answer(queue::Answer::AllowAlways)).is_err());
    // The owner still answers.
    let owner = f.core.handle(yes);
    assert!(matches!(owner, Ok(Reply::Ack)), "{owner:?}");
    drop(launches);
}

/// The pass asks again each time, so a read in the middle of a session stops the next ask's auto-allow; a seat whose
/// tool calls the core cannot see (an ACP agent) counts as one that read outside content.
#[test]
fn acp_permission_answers_stop_after_outside_content() {
    let home = scratch("taint-acp");
    let mut core = Sessions::open(&home).unwrap();
    let project = fs::canonicalize(&home).unwrap().join("project");
    core.settings
        .permission_answers
        .insert(project.clone(), true);
    let mut meta: Session = serde_json::from_value(serde_json::json!({
        "id": "seat-1", "kind": AgentKind::Claude, "project": project, "cwd": project, "label": "seat",
        "state": SessionState::Running, "agent_session_id": null, "agent_version": null,
        "untested": false, "pid": null,
    }))
    .unwrap();
    let answers = |meta: &Session| {
        super::super::refresh::acp_answers_permissions(&core.settings, &core.home, meta, None)
    };
    assert!(answers(&meta));
    crate::team::mark_outside(&home, "seat-1", Source::Web).unwrap();
    assert!(!answers(&meta), "a read mid-session stops it");
    meta.id = "seat-2".into();
    assert!(answers(&meta));
    meta.kind = AgentKind::Acp;
    assert!(!answers(&meta), "the core cannot see an ACP agent's reads");
    drop(core);
    let _ = fs::remove_dir_all(home);
}
