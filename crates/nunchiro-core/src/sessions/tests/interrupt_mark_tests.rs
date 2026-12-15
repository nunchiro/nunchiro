//! The mark an interrupt key leaves for the screen rule: it may end only the turn the key stopped.
use super::*;
use crate::sessions::observe::REREAD_STILL_MS;
use serde_json::json;
use std::time::{Duration, Instant};

/// A Claude whose input box comes back, with no working footer, once it reads one key.
fn claude(name: &str) -> Flood {
    let screen = |footer: &str| {
        format!(
            "\x1b[?2004l\x1b[2J\x1b[H{RULE}\r\n\u{276f} \r\n{RULE}\r\n  \u{23f5}\u{23f5} auto mode on{footer}\r\n"
        )
    };
    let working = screen(" \u{b7} esc to interrupt");
    let f = flood_script(
        name,
        working.as_bytes(),
        "cat burst\nhead -c 1 >/dev/null\ncat idle\n",
    );
    fs::write(f.home.join("idle"), screen(" (shift+tab to cycle)")).unwrap();
    wait_end(&f, working.len());
    f
}
/// A working turn, the Esc, and the first sight of the box: from here the box has to stay `REREAD_STILL_MS`.
fn stopped_at_the_box(name: &str) -> Flood {
    let mut f = claude(name);
    hook(&mut f, "UserPromptSubmit");
    f.core.tick().unwrap();
    stop_key(&mut f, &[]).unwrap();
    wait_for("the box after the Esc", &mut || {
        f.core.tick().unwrap();
        f.core.entries[&f.id].observer.at_box.is_some()
    });
    f
}
/// Ticks well past the time the box had to stay; the turn must read working at every tick.
fn assert_stays_working(f: &mut Flood) {
    let since = Instant::now();
    while since.elapsed() < Duration::from_millis(2 * REREAD_STILL_MS) {
        f.core.tick().unwrap();
        assert!(
            f.core.queue.attention(&f.id).working,
            "the new turn was ended by the old Esc after {:?}",
            since.elapsed()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn esc_stop_then_a_prompt_within_a_second_keeps_the_new_turn() {
    let mut f = stopped_at_the_box("int-stop-prompt");
    hook(&mut f, "Stop");
    hook(&mut f, "UserPromptSubmit");
    assert_stays_working(&mut f);
}

#[test]
fn the_end_of_the_stopped_turn_drops_the_mark() {
    let mut f = stopped_at_the_box("int-stop-drops");
    hook(&mut f, "Stop");
    f.core.tick().unwrap();
    let observer = &f.core.entries[&f.id].observer;
    assert!(observer.interrupted.is_none(), "still armed");
    assert!(observer.at_box.is_none(), "still timing the box");
}

/// Claude 2.1.326 fires no hook for an interrupted turn: the next prompt's own hook is the first news of it.
#[test]
fn a_prompt_after_an_esc_with_no_stop_keeps_the_new_turn() {
    let mut f = stopped_at_the_box("int-prompt");
    hook(&mut f, "UserPromptSubmit");
    assert_stays_working(&mut f);
}

#[test]
fn a_new_prompt_in_the_transcript_keeps_the_new_turn() {
    let mut f = stopped_at_the_box("int-record");
    let prompt = |uuid: &str, at: &str| json!({"type":"user","uuid":uuid,"timestamp":at,"message":{"role":"user","content":"next"}});
    // Written before the Esc and read late: the stopped turn's own prompt.
    read_transcript(&mut f, vec![prompt("u1", "2000-01-01T00:00:00.000Z")]);
    assert!(f.core.entries[&f.id].observer.interrupted.is_some());
    read_transcript(&mut f, vec![prompt("u2", "2099-01-01T00:00:00.000Z")]);
    assert_stays_working(&mut f);
}

/// A prompt's hook can reach the core after the Esc that stops that very prompt: the screen rule still ends the turn.
#[test]
fn a_prompt_sent_before_the_esc_still_ends_at_the_box() {
    let mut f = claude("int-late-hook");
    f.core.tick().unwrap();
    let before = queue::now_ms();
    std::thread::sleep(Duration::from_millis(5));
    stop_key(&mut f, &[]).unwrap();
    f.core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: f.id.clone(),
            event: "UserPromptSubmit".into(),
            payload: json!({"nunchiro_created": before}),
        }))
        .unwrap();
    assert!(f.core.queue.attention(&f.id).working);
    wait_for("the stopped turn ends", &mut || {
        f.core.tick().unwrap();
        !f.core.queue.attention(&f.id).working
    });
}
