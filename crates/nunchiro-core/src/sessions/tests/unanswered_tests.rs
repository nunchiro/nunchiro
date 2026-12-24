//! An outward request of an ACP agent that nobody answered: refused over the protocol, and the agent's turn goes on.
use super::*;
use crate::api::SessionReq;

#[test]
fn an_acp_agent_goes_on_after_its_outward_request_was_refused() {
    let home = scratch("unanswered-acp");
    let mut core = Sessions::open(&home).unwrap();
    let project = fs::canonicalize(&home).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    ledger
        .set_rule(&project, |p| {
            p.profile = Some("unattended".into());
            Ok(())
        })
        .unwrap();
    let (id, _) = next_switch_tests::start_fake_acp(&home, &project, &mut core, &[]);
    let sent = home.join("sent");
    core.handle(Request::Session(SessionReq::AgentSend {
        id: id.clone(),
        text: format!("outward:{}", sent.display()),
    }))
    .unwrap();
    let ticks = |core: &mut Sessions, until: &dyn Fn(&Sessions) -> bool| {
        for _ in 0..500 {
            core.tick().unwrap();
            if until(core) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    };
    assert!(ticks(&mut core, &|c| !c.queue.items_of(&id).is_empty()));
    assert!(core.queue.attention(&id).working);
    let asked = core.queue.items_of(&id).remove(0).observed_at;
    core.unattended_denies(asked + 10 * 60_000);
    assert!(core.queue.items_of(&id).is_empty(), "refused");
    let room = crate::room::Log::open(&home, &project).read().unwrap();
    let lines: Vec<&str> = room.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(
        lines,
        ["Timed out without approval: Publish. Asked by fake."]
    );
    assert!(
        ticks(&mut core, &|c| !c.queue.attention(&id).working),
        "the turn went on to its end"
    );
    assert!(!sent.exists(), "nothing ran");
    let _ = core.handle(Request::Stop);
}
