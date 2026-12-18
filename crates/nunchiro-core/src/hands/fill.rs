//! A saved password or a one-time code goes into one field of a lent app.
//!
//! The session names the field and what it needs, never which sign-in (`request`). The owner picks one on the card, and
//! their click, or the one they gave a moment ago for the other part of the same sign-in, lets one fill run. Before it
//! runs, the process gets its durable lock (`taint`), the live picture ends and what the core holds of the app is
//! dropped, as when the owner types by hand (`signin`). `nunchiro_safety::decide_fill` judges the place, the field and
//! the item each time. The helper writes the secret; the core never has it.
use super::gate::Authority;
use super::lease::{self, OpEnd, OpHold};
use super::step::{NewStep, StepAct};
use super::wait::{How, Outcome};
use super::{HandsCaller, OutboxBridge, broker, latch, log, signin, steer, step, taint, verbs};
use nunchiro_safety::secret::{
    Confirm, FieldFacts, FillFacts, FillPermit, FillRefusal, decide_fill,
};
use nunchiro_vocab::{FillKind, VaultItem, VerifiedPlace};
use nunchiro_wire::{HandsRefusalCode, HandsReply};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

/// The helper job that writes a secret into a field.
pub const FILL_OP: &str = "fill_secret";
const LOOK_WAIT: Duration = Duration::from_secs(8);
/// The helper can wait up to ten seconds for the next code.
const FILL_WAIT: Duration = Duration::from_secs(25);
/// How long one click holds: for its own fill, and for the code that comes after its password.
pub const ATTEMPT_MS: u64 = 2 * 60 * 1000;

/// The field behind a fill card.
#[derive(Debug, Clone)]
pub struct Target {
    pub index: u32,
    pub kind: FillKind,
    pub place: VerifiedPlace,
    pub plain: bool,
    /// Set when the owner picks a sign-in.
    pub click: Option<Click>,
}

/// The owner's pick of a sign-in. Everything it allows ends `ATTEMPT_MS` after `at_ms`, also what still waits then.
#[derive(Debug, Clone)]
pub struct Click {
    pub item: VaultItem,
    /// When they clicked, before Touch ID.
    pub at_ms: u64,
}

impl Click {
    fn until_ms(&self) -> u64 {
        self.at_ms.saturating_add(ATTEMPT_MS)
    }

    /// A clock that went back ends a click too.
    fn over(&self, now_ms: u64) -> bool {
        now_ms < self.at_ms || now_ms >= self.until_ms()
    }
}

/// What a session asks for.
pub(super) struct Asked<'a> {
    pub bundle_id: &'a str,
    pub snapshot_id: &'a str,
    pub index: u32,
    pub kind: FillKind,
    pub note: Option<&'a str>,
}

/// What is put in, for a sentence.
pub(crate) fn what(kind: FillKind) -> &'static str {
    match kind {
        FillKind::Password => "put a saved password",
        FillKind::Code => "put a one-time code",
    }
}

/// The card in one line. The app's own words for the field stay in the card's evidence.
pub(crate) fn card_text(kind: FillKind, place: &VerifiedPlace) -> String {
    format!("{} in {}", what(kind), place.app_name)
}

/// The owner's click for a password, good for the code that the same sign-in asks for next. A click for a code covers
/// nothing more.
#[derive(Clone)]
struct Attempt {
    stamp: steer::Stamp,
    bundle_id: String,
    click: Click,
    /// The code was asked for; true again only when nothing but the moment was wrong.
    taken: bool,
}

/// One for each `(home, session)`, in memory only.
type Attempts = HashMap<(PathBuf, String), Attempt>;

fn attempts() -> MutexGuard<'static, Attempts> {
    static ALL: LazyLock<Mutex<Attempts>> = LazyLock::new(Mutex::default);
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

fn attempt_key(home: &Path, session_id: &str) -> (PathBuf, String) {
    let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    (home, session_id.to_string())
}

/// Takes the attempt that covers a code here and now, once. A stop, a takeover and every new message give the session
/// another stamp, and one whose stamp, time or app is over is gone for good.
fn take_attempt(
    home: &Path,
    session_id: &str,
    stamp: &steer::Stamp,
    place: &VerifiedPlace,
    now_ms: u64,
) -> Option<Attempt> {
    let key = attempt_key(home, session_id);
    let mut all = attempts();
    let held = all.get_mut(&key)?;
    let origin = place.web.as_ref().map(|w| w.site.as_ref());
    let same_address = match (&held.click.item.origin, origin) {
        (None, None) => true,
        (Some(saved), Some(Some(site))) => *saved == site.origin,
        _ => false,
    };
    let holds = held.stamp == *stamp
        && !held.taken
        && !held.click.over(now_ms)
        && held.bundle_id.eq_ignore_ascii_case(&place.bundle_id)
        && same_address;
    if !holds {
        all.remove(&key);
        return None;
    }
    held.taken = true;
    Some(held.clone())
}

/// The helper asked for another moment, and nothing about the page or the field was wrong.
fn only_the_moment(res: &Result<Value, String>) -> bool {
    let reason = res.as_ref().ok().and_then(|data| data["reason"].as_str());
    matches!(reason, Some("owner_active" | "code_not_ready"))
}

#[derive(Deserialize)]
struct Field {
    secure: bool,
    single_line: bool,
    empty: bool,
    names: String,
    label: String,
}

/// The app and the field as the helper read them just now.
struct Look {
    seen: signin::Seen,
    electron: bool,
    browser: bool,
    field: Field,
    witness: String,
}

impl Look {
    fn decide(
        &self,
        place: &VerifiedPlace,
        kind: FillKind,
        item: Option<&VaultItem>,
        confirm: Confirm,
        fenced: bool,
    ) -> Result<FillPermit, FillRefusal> {
        decide_fill(&FillFacts {
            place,
            electron: self.electron,
            allow_browser: self.browser,
            field: FieldFacts {
                secure: self.field.secure,
                single_line: self.field.single_line,
                empty: self.field.empty,
                names: &self.field.names,
            },
            kind,
            item,
            confirm,
            fenced,
        })
    }
}

fn handed_off(reason: &str, detail: &str) -> String {
    HandsRefusalCode::Handoff.format(&format!("{reason}: {detail}"))
}

/// The helper did not go on. What it says is a word, never a text of the app.
fn not_now(data: &Value) -> String {
    let reason = data["reason"].as_str().unwrap_or("not_now");
    handed_off(
        reason,
        match reason {
            "ref_stale" | "snapshot_evicted" => steer::STALE.detail,
            _ => "nothing was filled",
        },
    )
}

fn refused(why: FillRefusal, bundle_id: &str) -> String {
    let next = match why {
        FillRefusal::NotSecure | FillRefusal::NotACodeField | FillRefusal::OtherItem => {
            "Check the field's number in a fresh snapshot".to_string()
        }
        _ => {
            format!("Ask the owner to do it by hand: `nunchiro hands handoff {bundle_id} sign-in`")
        }
    };
    handed_off(
        why.code(),
        &format!("{why}, so nothing was filled. {next}."),
    )
}

fn vault_refused(res: &Result<Value, String>) -> bool {
    let code = res.as_ref().err().and_then(|e| HandsRefusalCode::parse(e));
    code == Some(HandsRefusalCode::VaultLocked)
}

/// One fill on its way: for whom, where, and the moment it was decided in.
#[derive(Clone, Copy)]
struct Fill<'a> {
    home: &'a Path,
    session_id: &'a str,
    bundle: &'a str,
    snapshot_id: &'a str,
    stamp: &'a steer::Stamp,
    /// The click it runs under; none while the owner is still to be asked.
    click: Option<&'a Click>,
    /// What its jobs go to the helper under: the chat's lease while it asks, the held op once it runs.
    under: &'a Authority,
}

impl Fill<'_> {
    fn look(&self, index: u32) -> Result<Look, String> {
        let extra = json!({
            "caller_key": self.session_id,
            "snapshot_id": self.snapshot_id,
            "index": index,
        });
        let args = signin::spec(self.home, self.bundle, extra)?;
        let allow_browser = args["allow_browser"] != json!(false);
        let mut raw = broker::for_home(self.home).run("fill_look", args, self.under, LOOK_WAIT)?;
        if raw["handoff"] == json!(true) {
            return Err(not_now(&raw));
        }
        let field = serde_json::from_value(raw["field"].take());
        let witness = raw["witness_hash"].as_str().map(str::to_string);
        let (Ok(field), Some(witness)) = (field, witness) else {
            return Err(HandsRefusalCode::EffectBlocked
                .format("Nunchiro Hands could not read this field, so nothing was filled"));
        };
        Ok(Look {
            electron: raw["electron"] == json!(true),
            browser: allow_browser || raw["browser"] != json!(false),
            field,
            witness,
            seen: signin::verified(self.home, self.bundle, raw)?,
        })
    }

    /// The owner can have stopped the session, taken the app over or written to the session since, and their click can be
    /// too old by now.
    fn still_steered(&self) -> Result<(), String> {
        if self.click.is_some_and(|c| c.over(crate::queue::now_ms())) {
            return Err(handed_off(
                "click_expired",
                "the owner's click is older than two minutes, so nothing was filled",
            ));
        }
        if latch::covers(self.home, self.session_id, self.bundle) {
            return Err(latch::stopped());
        }
        steer::check_act(self.home, self.session_id, self.bundle, self.snapshot_id)
            .map_err(steer::Held::told)?;
        if !steer::current(self.home, self.session_id, self.stamp) {
            return Err(step::superseded());
        }
        Ok(())
    }

    /// Runs the fill under its started op, once, and settles the op.
    fn run(
        &self,
        hold: OpHold,
        target: &Target,
        witness: &str,
        item: &VaultItem,
        confirm: Confirm,
    ) -> (OpEnd, Result<Value, String>) {
        let (end, res) = self.lock_and_fill(target, witness, item, confirm);
        if lease::for_home(self.home).settle_op(hold, end) {
            lease::end_if_unused(self.home, self.bundle);
        }
        (end, res)
    }

    fn lock_and_fill(
        &self,
        target: &Target,
        witness: &str,
        item: &VaultItem,
        confirm: Confirm,
    ) -> (OpEnd, Result<Value, String>) {
        let nothing = |e: String| (OpEnd::NotStarted, Err(e));
        // Held to the end: a proof that the form is gone, read before the fill, must not end the lock after it.
        let _one = signin::one_at_a_time();
        let look = match self.ready(target, witness, item, confirm) {
            Ok(look) => look,
            Err(e) => return nothing(e),
        };
        let mut lock = look.seen.lock(crate::queue::now_ms());
        if target.plain {
            // A code that shows can stay on the screen as text when its field is gone.
            lock.form = None;
        }
        let new = match taint::add_fill(self.home, lock.clone()) {
            Ok(new) => new,
            Err(e) => {
                return nothing(HandsRefusalCode::EffectBlocked.format(&format!(
                    "the sign-in lock was not written, so nothing was filled: {e}"
                )));
            }
        };
        let (started, res) = match self.fence(&look, &lock, target, item, confirm) {
            Ok(args) => broker::for_home(self.home).run_fill(args, self.under, FILL_WAIT),
            Err(e) => (false, Err(e)),
        };
        // The vault refuses before the write. After any other error the secret can be in the field.
        let end = match started && !vault_refused(&res) {
            true => OpEnd::of_reply(&res),
            false => OpEnd::NotStarted,
        };
        if new
            && end == OpEnd::NotStarted
            && let Err(e) = taint::remove(self.home, &lock)
        {
            eprintln!("hands: a sign-in lock without a sign-in stays: {e}");
        }
        (end, res)
    }

    /// Everything that was true when the session asked is read again.
    fn ready(
        &self,
        target: &Target,
        witness: &str,
        item: &VaultItem,
        confirm: Confirm,
    ) -> Result<Look, String> {
        self.still_steered()?;
        let look = self.look(target.index)?;
        if look.witness != witness || look.field.secure == target.plain {
            return Err(steer::STALE.told());
        }
        let place = look.seen.place();
        if place != target.place {
            return Err(handed_off(
                "address_changed",
                "this is another page or app than before, so nothing was filled",
            ));
        }
        match look.decide(&place, target.kind, Some(item), confirm, false) {
            Err(FillRefusal::NotFenced) => Ok(look),
            Err(why) => Err(refused(why, self.bundle)),
            Ok(_) => Err(refused(FillRefusal::NotFenced, self.bundle)),
        }
    }

    /// Ends the live picture and drops every view of the app, then names the one write that is allowed now.
    fn fence(
        &self,
        look: &Look,
        lock: &taint::Lock,
        target: &Target,
        item: &VaultItem,
        confirm: Confirm,
    ) -> Result<Value, String> {
        signin::drain(self.home, lock, self.under)?;
        signin::forget_views(self.home, &lock.bundle_id);
        let permit = look
            .decide(&target.place, target.kind, Some(item), confirm, true)
            .map_err(|why| refused(why, self.bundle))?;
        self.still_steered()?;
        signin::spec(
            self.home,
            self.bundle,
            json!({
                "caller_key": self.session_id,
                "session": self.session_id,
                "snapshot_id": self.snapshot_id,
                "index": target.index,
                "steering_epoch": self.stamp.epoch,
                "approved": confirm == Confirm::Click,
                "badge": "run",
                "item": permit.item(),
                "kind": permit.kind().as_str(),
                "plain": permit.plain(),
                "origin": permit.origin(),
                "expected_witness_hash": look.witness,
                "field_names": look.field.names,
                "until_ms": self.click.map(Click::until_ms),
                "pid": lock.pid,
                "start_sec": lock.start_sec,
                "start_usec": lock.start_usec,
            }),
        )
    }

    /// Shows the fill in the list of steps and says in one line how it went.
    fn told(&self, kind: FillKind, app: &str, end: OpEnd, res: &Result<Value, String>) -> Outcome {
        let (how, line) = outcome(kind, app, end, res);
        let status = match (how, end) {
            (How::Yes, _) => log::StepLogStatus::Ok,
            (_, OpEnd::NotStarted) => log::StepLogStatus::Refused,
            _ => log::StepLogStatus::MayHaveRun,
        };
        log::for_home(self.home).record(log::NewStepLog {
            ts_ms: crate::queue::now_ms(),
            session_id: Some(self.session_id.to_string()),
            bundle_id: self.bundle.to_string(),
            verb: "fill".into(),
            status,
            summary: format!("{} in {app}", what(kind)),
            ring_png_id: None,
            ring: None,
        });
        Outcome { how, line }
    }
}

const LOCKED_NOW: &str = "The app is locked for you now: you get labels and no text, and you cannot act in it until the sign-in form is gone. The owner presses the sign-in button. If it asks for a code next, take a fresh snapshot and use `nunchiro hands code`.";

fn outcome(kind: FillKind, app: &str, end: OpEnd, res: &Result<Value, String>) -> (How, String) {
    let kept = res.as_ref().is_ok_and(|data| data["kept"] == json!(true));
    let did = match kind {
        FillKind::Password => "the saved password",
        FillKind::Code => "a one-time code",
    };
    let why = match res {
        Ok(data) => not_now(data),
        Err(e) => e.clone(),
    };
    match end {
        OpEnd::Ran if kept => (
            How::Yes,
            format!("The owner said yes, and Nunchiro put {did} into {app}. {LOCKED_NOW}"),
        ),
        OpEnd::Ran => (
            How::Unsure,
            format!(
                "The owner said yes, but {app} did not keep {did} in its field. Do not try again: ask the owner to sign in by hand with a hand-off. {LOCKED_NOW}"
            ),
        ),
        OpEnd::NotStarted => (
            How::No,
            format!(
                "Nunchiro did not put {did} into {app}: {why}. Take a fresh snapshot and ask again if it is still needed."
            ),
        ),
        OpEnd::MayHaveRun => (
            How::Unsure,
            format!(
                "Nunchiro tried once to put {did} into {app}, and it may be there: {why}. Do not try again; ask the owner to look. {LOCKED_NOW}"
            ),
        ),
    }
}

/// A session asks for a password or a code in a field.
pub(super) fn request(
    home: &Path,
    caller: &HandsCaller,
    asked: &Asked<'_>,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    verbs::check_hands_caller(caller)?;
    let Some(session_id) = caller.session_id.as_deref() else {
        return Err(HandsRefusalCode::UnsupportedOp
            .format("hands_fill_request must be called from an agent session"));
    };
    let stamp = steer::stamp(home, session_id);
    let (permit, _) = verbs::permit_for(home, caller, asked.bundle_id)?;
    let (bundle, team) = (permit.bundle_id().to_string(), permit.team_id().to_string());
    drop(permit);
    let now_ms = crate::queue::now_ms();
    let Some(lease) = lease::for_home(home).live_lease(session_id, &bundle, &team, now_ms) else {
        return Err(HandsRefusalCode::AppDenied
            .format("this chat has no Hands lease for that app; request one first"));
    };
    if super::autonomy::unattended(home, session_id, outbox) {
        super::autonomy::end_unattended(
            home,
            session_id,
            crate::queue::receipt::HandsEnd::NeedsYou,
            outbox,
        );
        return Err(lease::run_over());
    }
    let under = lease.under();
    let fill = Fill {
        home,
        session_id,
        bundle: &bundle,
        snapshot_id: asked.snapshot_id,
        stamp: &stamp,
        click: None,
        under: &under,
    };
    // Before anything that could arm the helper.
    fill.still_steered()?;
    verbs::ensure_kill_switch_for_session_action(home, session_id, &bundle, &team)?;
    let look = fill.look(asked.index)?;
    let place = look.seen.place();
    match look.decide(&place, asked.kind, None, Confirm::No, false) {
        Ok(_) | Err(FillRefusal::NotConfirmed) => {}
        Err(why) => return Err(refused(why, &bundle)),
    }
    let target = Target {
        index: asked.index,
        kind: asked.kind,
        place,
        plain: !look.field.secure,
        click: None,
    };
    if !target.plain
        && target.kind == FillKind::Code
        && let Some(outcome) = fill.run_attempt(&target, &look.witness, &team)?
    {
        return Ok(HandsReply::VerbResult {
            verb: "fill".into(),
            data: json!({ "answer": outcome.how.word(), "line": outcome.line }),
        });
    }
    let label = step::clean_line(&look.field.label, 80);
    let card_id = outbox.ask_hands_step(
        crate::queue::OwnerAsk::HandsFill {
            space: session_id.to_string(),
            kind: asked.kind,
            place: target.place.clone(),
            field: (!label.is_empty()).then_some(label),
            plain: target.plain,
            state: format!("{}:{}:{}", asked.snapshot_id, asked.index, look.witness),
            note: signin::note_line(asked.note),
        },
        NewStep {
            session_id: session_id.to_string(),
            bundle_id: bundle.clone(),
            team_id: team,
            snapshot_id: asked.snapshot_id.to_string(),
            act: StepAct::Fill(Box::new(target)),
            state_hash: look.witness,
            stamp: stamp.clone(),
        },
    )?;
    Ok(HandsReply::LeaseRequested {
        waiting: format!(
            "OWNER_ASKED: the owner has a card ({card_id}) to {} in {bundle}. Only they choose which sign-in. End your turn now and do not type it yourself; a message brings the answer within {} minutes.",
            what(asked.kind),
            crate::browser::step::STEP_EXPIRE_MS / 60_000
        ),
        card_id,
        bundle_id: bundle,
    })
}

impl Fill<'_> {
    /// Fills at once when the owner's last click covers it. `None`: they are asked with a card.
    fn run_attempt(
        &self,
        target: &Target,
        witness: &str,
        team: &str,
    ) -> Result<Option<Outcome>, String> {
        let now_ms = crate::queue::now_ms();
        let attempt = take_attempt(
            self.home,
            self.session_id,
            self.stamp,
            &target.place,
            now_ms,
        );
        let Some(attempt) = attempt else {
            return Ok(None);
        };
        let leases = lease::for_home(self.home);
        let hold = leases.reserve_op(self.session_id, self.bundle, team, now_ms)?;
        if let Err(e) = leases.start_op(&hold, now_ms) {
            leases.settle_op(hold, OpEnd::NotStarted);
            return Err(e.told());
        }
        // Nobody said Yes to this one fill: it runs under the lease it was set aside from.
        let under = hold.under(false);
        let fill = Fill {
            click: Some(&attempt.click),
            under: &under,
            ..*self
        };
        let item = &attempt.click.item;
        let (end, res) = fill.run(hold, target, witness, item, Confirm::Attempt);
        if vault_refused(&res) {
            // The helper started again since, so the owner opens the vault with a click.
            return Ok(None);
        }
        let told = self.told(target.kind, &target.place.app_name, end, &res);
        // A click that came meanwhile is the only one that counts.
        if end == OpEnd::NotStarted
            && only_the_moment(&res)
            && let Some(held) = attempts().get_mut(&attempt_key(self.home, self.session_id))
            && held.click.at_ms == attempt.click.at_ms
        {
            held.taken = false;
        }
        Ok(Some(told))
    }
}

/// The owner picked a sign-in on the card: the fill runs once, off the registry lock, with every check done again.
pub(super) fn run_approved(home: &Path, s: &NewStep, target: &Target, hold: OpHold) -> Outcome {
    let under = hold.under(true);
    let fill = Fill {
        home,
        session_id: &s.session_id,
        bundle: &s.bundle_id,
        snapshot_id: &s.snapshot_id,
        stamp: &s.stamp,
        click: target.click.as_ref(),
        under: &under,
    };
    // Each click ends what the one before it allowed.
    attempts().remove(&attempt_key(home, &s.session_id));
    let app = target.place.app_name.as_str();
    let Some(click) = &target.click else {
        if lease::for_home(home).settle_op(hold, OpEnd::NotStarted) {
            lease::end_if_unused(home, &s.bundle_id);
        }
        let res = Err(refused(FillRefusal::NotConfirmed, &s.bundle_id));
        return fill.told(target.kind, app, OpEnd::NotStarted, &res);
    };
    let (end, res) = fill.run(hold, target, &s.state_hash, &click.item, Confirm::Click);
    let told = fill.told(target.kind, app, end, &res);
    if told.how == How::Yes && target.kind == FillKind::Password && click.item.has_totp {
        let attempt = Attempt {
            stamp: s.stamp.clone(),
            bundle_id: s.bundle_id.clone(),
            click: click.clone(),
            taken: false,
        };
        attempts().insert(attempt_key(home, &s.session_id), attempt);
    }
    told
}

#[cfg(test)]
#[path = "fill_tests.rs"]
mod tests;
