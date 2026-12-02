//! `nunchiro hook mac [--done]`: Claude's PreToolUse and PostToolUse hooks for `Bash` (sessions/spawn.rs
//! `claude_own_hooks`). Before the call it asks the core for a slot on this Mac (`nunchiro_core::governor`) and waits
//! while it is told to, asking again every two seconds; after it, it frees the slot. It never refuses a call: no
//! output, exit 0, and a core that is down or a session it cannot read lets the call go at once.
use nunchiro_core::queue::journal::Event;
use std::{io::Read, path::Path, thread, time::Duration};

/// Asked again this often while the call waits; the core counts a waiter that stopped asking as gone.
const EVERY: Duration = Duration::from_secs(2);
/// Then the call goes anyway, before Claude's own hour for the hook runs out.
const AT_MOST: Duration = Duration::from_secs(59 * 60);

pub fn run(home: &Path, done: bool) {
    let mut input = vec![];
    if std::io::stdin()
        .take(1 << 20)
        .read_to_end(&mut input)
        .is_err()
    {
        return;
    }
    let Ok(call) = serde_json::from_slice::<serde_json::Value>(&input) else {
        return;
    };
    let payload = serde_json::json!({
        "tool_use_id": call["tool_use_id"],
        "agent_id": call["agent_id"],
        "tool_input": {"command": call["tool_input"]["command"]},
    });
    let Ok(id) = std::env::var("NUNCHIRO_SESSION") else {
        return;
    };
    let ask = |event: &str| {
        let event = Event::new(id.clone(), event.into(), payload.clone()).ok()?;
        let none = &mut || {};
        crate::hook::exchange(
            home,
            &event,
            nunchiro_core::queue::now_ms(),
            Duration::ZERO,
            none,
        )
        .ok()
        .flatten()
    };
    if done {
        ask("MacDone");
        return;
    }
    let began = std::time::Instant::now();
    while began.elapsed() < AT_MOST {
        match ask("MacWait") {
            Some(d) if d["mac"] == "wait" => thread::sleep(EVERY),
            _ => return,
        }
    }
}
