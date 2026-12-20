use super::*;

#[test]
fn scoped_acp_launch_flags_keep_mounted_skills() {
    use crate::sessions::launch_plan::{
        acp_scope,
        tests::{fixture, worker_row},
    };
    let (home, _, task) = fixture("acp-flags");
    let mut sessions = Sessions::open(&home).unwrap();
    let mut row = worker_row(&task, "editor");
    row.kind = AgentKind::Acp;
    let mut launch = sessions.launch(StartSession::empty(row.kind, task.place));
    launch.runtime.row = row.skill_seat.clone();
    row.skill_seat = acp_scope(row.skill_seat, true);
    sessions.entries.insert(
        row.id.clone(),
        crate::sessions::persist::loaded_entry(&home, row.clone()),
    );
    sessions.apply_launch_flags(&mut row, &launch, true);
    for meta in [&row, &sessions.entries[&row.id].meta] {
        assert_eq!(meta.skill_seat.as_ref().unwrap().reason, "skills");
    }
}
