//! A Codex staffing note (`ledger::staffed`) makes a staffed reviewer read-only only when its planner's own start takes
//! it: a start from a caller this core does not hold (an outside token, a session relayed from another Mac) takes
//! neither a lead's note nor the user's own.
use super::*;

#[test]
fn a_start_from_a_caller_the_core_does_not_hold_takes_no_note() {
    let home = scratch("staff-note");
    let mut core = Sessions::open(&home).unwrap();
    let lead = cat_as(&mut core, &home, AgentKind::Claude);
    let launch = core.launch(StartSession {
        account: None,
        kind: AgentKind::Codex,
        project: home.clone(),
        worktree: false,
        label: "Reviewer · keys".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
    });
    let now = queue::now_ms();
    for planner in [Some(lead.as_str()), None] {
        crate::ledger::staffed("t-note", "Reviewer · keys", vec![], now, planner);
        for outside in ["token-abc", "relayed-session"] {
            assert!(
                !core.start_takes_note("t-note", &launch, outside),
                "{outside} took {planner:?}'s note"
            );
        }
    }
    // The lead's own note, by the lead's own start: taken.
    crate::ledger::staffed("t-note", "Reviewer · keys", vec![], now, Some(&lead));
    assert!(core.start_takes_note("t-note", &launch, &lead));
    let _ = fs::remove_dir_all(home);
}
