//! A card can point only to the window and ring seen by its own precheck. No card text goes back.
use super::{
    HandsCaller, HandsReply, OutboxBridge, broker, gate::Authority, latch, lease, steer, step,
    taint,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone)]
struct Target {
    session: String,
    bundle: String,
    stamp: steer::Stamp,
    args: Value,
    seen: Instant,
}
type Cards = HashMap<(PathBuf, String), Target>;
static CARDS: LazyLock<Mutex<Cards>> = LazyLock::new(Default::default);
const LIFE: Duration = Duration::from_millis(crate::browser::step::STEP_EXPIRE_MS);

pub(super) fn refused() -> String {
    "guide_not_allowed: this control cannot be highlighted".into()
}

pub(super) fn remember(
    home: &Path,
    card: &str,
    sid: &str,
    app: &str,
    w: &step::LiveElementWitness,
    stamp: &steer::Stamp,
) {
    let (Some(window), Some(pid), Some(ring)) = (w.guide_window, w.guide_pid, &w.element_ring)
    else {
        return;
    };
    if w.pid_start_stamp.is_empty() || window == 0 || pid <= 0 {
        return;
    }
    let args = json!({
        "window":window, "pid":pid, "pid_start_stamp":w.pid_start_stamp, "ring":ring,
        "caller_key":sid, "steering_epoch":stamp.epoch, "bundle_id":app
    });
    let mut cards = CARDS.lock().unwrap_or_else(|e| e.into_inner());
    cards.retain(|_, t| t.seen.elapsed() < LIFE);
    cards.insert(
        (home.to_owned(), card.to_owned()),
        Target {
            session: sid.into(),
            bundle: app.into(),
            stamp: stamp.clone(),
            args,
            seen: Instant::now(),
        },
    );
}

pub(super) fn begin(home: &Path, card: Option<&str>, revision: u64) -> u64 {
    let (token, old) = lease::for_home(home).start_guide(card, revision);
    // A failed replacement must not leave the previous ring on screen.
    if let Some(id) = old {
        broker::for_home(home).hide_guide(id);
    }
    let path = home.to_owned();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(6));
        finish(&path, token);
    });
    token
}
pub(super) fn finish(home: &Path, token: u64) {
    if lease::for_home(home).end_guide(token) {
        broker::for_home(home).hide_guide(token);
        lease::disarm_if_idle(home);
    }
}
pub(crate) fn hide(home: &Path, card: &str) {
    if let Some(token) = lease::for_home(home).guide_for(card) {
        finish(home, token);
    }
}

pub(super) fn preview(
    home: &Path,
    caller: &HandsCaller,
    card: &str,
    show: bool,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    super::check_owner_not_under_holder(caller)?;
    if !caller.owner_window || card.trim().is_empty() {
        return Err(refused());
    }
    if !show {
        hide(home, card);
        return Ok(HandsReply::Ack);
    }
    let target = CARDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(home.to_owned(), card.into()))
        .cloned()
        .ok_or_else(refused)?;
    let broker = broker::for_home(home);
    let ticket = broker.app_ticket(&target.bundle);
    let valid = || {
        target.seen.elapsed() < LIFE
            && outbox.preview_open(card, &target.session, &target.bundle)
            && steer::current(home, &target.session, &target.stamp)
            && steer::check_read(home, &target.bundle).is_ok()
            && !latch::covers(home, &target.session, &target.bundle)
            && !taint::locked(home, &target.bundle)
            && broker.is_open(&ticket)
    };
    if !valid() {
        return Err(refused());
    }
    // A reconnect clears guides from the previous helper. Start this guide only after arming.
    lease::ensure_kill_switch_armed(home, &Authority::Owner)?;
    let token = begin(home, Some(card), super::authority::revision(home));
    let run = || {
        let current = || valid() && lease::for_home(home).guide_for(card) == Some(token);
        if !current() {
            return Err(refused());
        }
        let mut args = target.args.clone();
        args["guide_id"] = json!(token);
        let reply = broker.run_picture(
            "guide_preview",
            &ticket,
            args,
            &Authority::Owner,
            Duration::from_secs(2),
        )?;
        if reply["ok"] != true || !current() {
            return Err(refused());
        }
        Ok(HandsReply::Ack)
    };
    let result = run();
    if result.is_err() {
        // The token may already be gone. Another active guide still protects its own arm.
        lease::for_home(home).end_guide(token);
        broker.hide_guide(token);
        lease::disarm_if_idle(home);
    }
    result
}
