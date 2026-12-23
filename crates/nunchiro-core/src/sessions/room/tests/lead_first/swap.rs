//! A replaced core: the Lead it handed over still hears its workers.
use super::*;

#[test]
fn after_the_core_is_replaced_a_question_goes_to_the_lead_again() {
    // This core's own wind-down, and the mark an older core left in the files.
    for (name, stored) in [("lf-swap", false), ("lf-swap-old", true)] {
        let (mut f, lead, worker, _) = led(name);
        let spare = f.home.join("spare");
        fs::create_dir_all(&spare).unwrap();
        let mut core = std::mem::replace(&mut f.core, Sessions::open(&spare).unwrap());
        core.leave().unwrap();
        core.live_leaders().unwrap(); // a request that waited on the lock
        if stored {
            core.queue.close(&lead, true).unwrap();
        }
        drop(core);
        f.core = Sessions::open(&f.home).unwrap();
        asks(&mut f, &worker);
        assert_eq!(first(&f).lead, lead);
        pass(&mut f);
        assert!(cards(&f).is_empty(), "{name}: it went to the owner");
    }
}
