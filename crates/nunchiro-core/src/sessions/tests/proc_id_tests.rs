//! ORCH-2 O2-05: a running session's store record keeps its agent's process identity from the launch.
use super::*;

#[test]
fn a_saved_running_session_keeps_its_agent_proc_id() {
    let (core, home, target, _) = two_shells("proc-id");
    core.save().unwrap();
    let (pid, started) = {
        let pty = core.entries[&target].pty.as_ref().expect("attached");
        (pty.pid(), pty.agent_started().expect("start time"))
    };
    let live = crate::store::load_live(&home).unwrap().1;
    let id = live[&target].proc_id.expect("proc id kept");
    assert_eq!((id.pid, id.pgid, id.birth_us), (pid, pid, started));
    // The kept identity names the live agent, so the core may signal it, and nothing proves it destroyed.
    assert!(crate::proc_id::may_signal(
        &id,
        crate::proc_id::look(id.pid)
    ));
    assert_eq!(
        crate::proc_id::fate(&id, None, Some(false), crate::proc_id::look(id.pid)),
        crate::proc_id::Fate::Unknown
    );
    finish(core, home);
}
