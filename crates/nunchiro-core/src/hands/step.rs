//! Witnessed Mac-app Hands `Step`, `Lease`, and `Pay` hand-off state and card builders.
//!
//! Lives in L2 (`domains`) with zero imports from `sessions` (L3): `sessions` calls down into
//! this module to apply owner answers, expire 30-minute cards, and clear state on session close.
mod witness;

pub use witness::{
    EditableFieldValue, HandsLeaseTarget, HandsStepWitness, LiveElementWitness, TargetAncestor,
    clean_line, step_text, strip_unread_count, verb_summary, witness_state_hash,
    witness_state_hash_for_class,
};

use super::broker;
use super::lease::{self, OpEnd, OpHold, StartRefused};
use super::steer::{self, Stamp};
use super::wait;
use crate::browser::step::{FIELDS_MAX, Field, HandoffReason, STEP_EXPIRE_MS};
use crate::queue::{Asked, AskedHow, OwnerAsk, Queue};
use nunchiro_wire::{HandVerb, HandsRefusalCode};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use witness::TEXT_MAX;

/// One witnessed Step as its card was raised: what a Yes runs, and the moment it was decided in.
#[derive(Debug, Clone)]
pub struct NewStep {
    pub session_id: String,
    pub bundle_id: String,
    pub team_id: String,
    pub snapshot_id: String,
    pub act: StepAct,
    pub state_hash: String,
    pub stamp: Stamp,
}

/// What the owner's Yes runs.
#[derive(Debug, Clone)]
pub enum StepAct {
    Verb(HandVerb),
    Fill(Box<super::fill::Target>),
}

/// A Step whose card waits for the owner. It holds the one op its Yes runs.
#[derive(Debug)]
pub struct OpenStep {
    pub step: NewStep,
    pub hold: OpHold,
    /// The owner ticked "Remember this button" on their Yes.
    pub remember: bool,
}

/// The open Steps of a home, by card id. In memory only: after a core restart a card's Yes finds nothing here and is
/// refused, so nothing runs on what an earlier core saw.
type StepBook = HashMap<String, OpenStep>;

fn book(home: &Path) -> Arc<Mutex<StepBook>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<StepBook>>>>> = OnceLock::new();
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(key).or_default().clone()
}

fn with_book<T>(home: &Path, f: impl FnOnce(&mut StepBook) -> T) -> T {
    let arc = book(home);
    let mut b = arc.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut b)
}

/// Raises the card of a Step and sets its op aside. The same question asked again keeps its card and its one op; a
/// card it takes the place of gives its op back first. Runs under the registry lock that owns `queue`, so no Yes can
/// come between the card and its op.
pub(crate) fn raise(
    queue: &mut Queue,
    asker: &str,
    ask: OwnerAsk,
    step: NewStep,
    now_ms: u64,
) -> Result<String, String> {
    let home = queue.home().to_path_buf();
    if !steer::current(&home, &step.session_id, &step.stamp) {
        return Err(superseded());
    }
    let Asked { id, how } = queue.ask_owner_as(asker, ask)?;
    match how {
        AskedHow::Created => {}
        AskedHow::Reused => {
            if with_book(&home, |b| {
                b.get(&id).is_some_and(|o| o.step.stamp == step.stamp)
            }) {
                return Ok(id);
            }
            close(&home, &id);
        }
        AskedHow::Replaced(old) => old.iter().for_each(|card| close(&home, card)),
    }
    let hold = match lease::for_home(&home).reserve_op(
        &step.session_id,
        &step.bundle_id,
        &step.team_id,
        now_ms,
    ) {
        Ok(hold) => hold,
        Err(e) => {
            queue.answer_owner(|i| i.id == id)?;
            return Err(e);
        }
    };
    broker::for_home(&home).pin_snapshot(&step.session_id, &step.snapshot_id, &id);
    with_book(&home, |b| {
        let remember = false;
        let open = OpenStep {
            step,
            hold,
            remember,
        };
        b.insert(id.clone(), open)
    });
    Ok(id)
}

/// The refusal of a Step from before the session was steered.
pub(crate) fn superseded() -> String {
    HandsRefusalCode::Handoff.format(
        "step_superseded: the owner or a new message moved this session on, so nothing ran; take a fresh snapshot and decide again",
    )
}

/// Why a Yes cannot run its Step now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotNow {
    /// The session moved on, the lease was revoked, or the core restarted: the card has nothing left to run.
    Superseded,
    /// Another session has the app (its id is for the owner only). The card stays.
    Busy(String),
    /// The kill-switch is not armed. The card stays.
    NotReady,
}

/// Takes the Step of a card for its one run. Checks under the book's lock that the session was not steered since, and
/// takes the app for this op. On `Busy` and `NotReady` the Step stays open.
pub fn claim(home: &Path, card_id: &str, now_ms: u64) -> Result<OpenStep, NotNow> {
    let claimed = with_book(home, |b| {
        let open = b.get(card_id).ok_or(NotNow::Superseded)?;
        if !steer::current(home, &open.step.session_id, &open.step.stamp) {
            return Err(NotNow::Superseded);
        }
        lease::for_home(home)
            .start_op(&open.hold, now_ms)
            .map_err(|e| match e {
                StartRefused::Busy(other) => NotNow::Busy(other),
                StartRefused::Revoked | StartRefused::Over | StartRefused::RunOver => {
                    NotNow::Superseded
                }
                StartRefused::NotReady => NotNow::NotReady,
            })?;
        b.remove(card_id).ok_or(NotNow::Superseded)
    });
    super::guide::hide(home, card_id);
    claimed
}

/// Whether the card still has a Step that a Yes could run.
pub(crate) fn is_open(home: &Path, card_id: &str) -> bool {
    with_book(home, |b| b.contains_key(card_id))
}

/// The Hands Step cards of `queue` that have no open Step: a Yes on them runs nothing. A helper that went away and a
/// core restart leave such cards. Asked under the registry lock, where a card and its Step come and go together.
pub(crate) fn dead_cards(queue: &Queue) -> Vec<String> {
    let home = queue.home();
    queue
        .owner_items()
        .into_iter()
        .filter(|i| {
            matches!(
                i.owner,
                Some(OwnerAsk::Step { hands: Some(_), .. } | OwnerAsk::HandsFill { .. })
            )
        })
        .map(|i| i.id)
        .filter(|card| !is_open(home, card))
        .collect()
}

/// The card is gone without a run: its op goes back to the lease and its snapshot is no longer kept.
pub fn close(home: &Path, card_id: &str) {
    super::guide::hide(home, card_id);
    if let Some(open) = with_book(home, |b| b.remove(card_id)) {
        give_back(home, card_id, open);
    }
    // Whoever closed the card told the session why; a call that still waits for it has nothing more to wait for.
    wait::close_card(home, card_id);
}

/// Ends a Step that did not run.
pub(crate) fn give_back(home: &Path, card_id: &str, open: OpenStep) {
    broker::for_home(home).unpin_snapshot(card_id);
    if lease::for_home(home).settle_op(open.hold, OpEnd::NotStarted) {
        lease::end_if_unused(home, &open.step.bundle_id);
    }
}

/// Closes every open Step `hit` picks and returns their card ids.
fn close_where(home: &Path, hit: impl Fn(&str, &NewStep) -> bool) -> Vec<String> {
    let gone: Vec<(String, OpenStep)> = with_book(home, |b| {
        let ids: Vec<String> = b
            .iter()
            .filter(|(card, open)| hit(card, &open.step))
            .map(|(card, _)| card.clone())
            .collect();
        ids.into_iter()
            .filter_map(|card| b.remove_entry(&card))
            .collect()
    });
    gone.into_iter()
        .map(|(card, open)| {
            give_back(home, &card, open);
            card
        })
        .collect()
}

/// Closes the open Steps of `session_id`.
pub fn end_session(home: &Path, session_id: &str) -> Vec<String> {
    close_where(home, |_, s| s.session_id == session_id)
}

/// Closes the open Steps of `(session_id, bundle_id)`.
pub fn invalidate_for(home: &Path, session_id: &str, bundle_id: &str) -> Vec<String> {
    close_where(home, |_, s| {
        s.session_id == session_id && s.bundle_id.eq_ignore_ascii_case(bundle_id.trim())
    })
}

/// Closes the open Steps in `bundle_id` (called on `AppRevoke`).
pub fn revoke_bundle(home: &Path, bundle_id: &str) -> Vec<String> {
    close_where(home, |_, s| {
        s.bundle_id.eq_ignore_ascii_case(bundle_id.trim())
    })
}

/// Closes every open Step (called on global `LeaseRevoke { lease_id: None, .. }`).
pub fn revoke_all(home: &Path) -> Vec<String> {
    close_where(home, |_, _| true)
}

/// Closes the Steps whose card left the queue by a path that did not say so.
pub(crate) fn sweep(queue: &Queue) {
    let home = queue.home();
    if with_book(home, |b| b.is_empty()) {
        return;
    }
    close_where(home, |card, _| queue.owner_decision(card).is_none());
}

/// Builds a Mac-only `OwnerAsk::Lease` card for an app that is on the owner's list.
pub fn build_lease_card(
    session_id: &str,
    bundle_id: &str,
    team_id: &str,
    app_name: Option<String>,
    note: Option<&str>,
) -> OwnerAsk {
    let target = HandsLeaseTarget {
        bundle_id: bundle_id.to_string(),
        team_id: team_id.to_string(),
        app_name,
        ..HandsLeaseTarget::default()
    };
    lease_card(session_id, target, note)
}

/// The `OwnerAsk::Lease` card for `target`. Its names come from an app's own bundle, so they are cleaned here.
pub(crate) fn lease_card(
    session_id: &str,
    mut target: HandsLeaseTarget,
    note: Option<&str>,
) -> OwnerAsk {
    let clean = |text: Option<String>| {
        text.map(|n| clean_line(&n, TEXT_MAX))
            .filter(|n| !n.is_empty())
    };
    target.app_name = clean(target.app_name);
    target.maker = clean(target.maker);
    target.personal = nunchiro_safety::holds_personal_data(&target.bundle_id);
    let host = target.display_name();
    OwnerAsk::Lease {
        space: session_id.to_string(),
        host,
        note: crate::browser::step::note(note),
        hands: Some(target),
    }
}

fn is_text_input_role(role: &str) -> bool {
    matches!(
        role,
        "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox" | "AXDateField"
    )
}

fn format_selected_rows_display(rows: &[String], total_count: Option<usize>) -> String {
    let total = total_count.unwrap_or(rows.len()).max(rows.len());
    if rows.is_empty() {
        return if total > 0 {
            format!("{total} selected")
        } else {
            String::new()
        };
    }
    let more = |shown: usize| match total.saturating_sub(shown) {
        0 => String::new(),
        n => format!(" (+{n} more)"),
    };
    // Show the most whole names that fit, so the count covers every name that is not on the line.
    let mut names = String::new();
    let mut line = None;
    for (i, name) in rows.iter().enumerate() {
        if i > 0 {
            names.push_str(", ");
        }
        names.push_str(name);
        let candidate = format!("{names}{}", more(i + 1));
        if candidate.chars().count() <= TEXT_MAX {
            line = Some(candidate);
        }
    }
    // Not even the first name fits: cut that one name and still count the others.
    line.unwrap_or_else(|| {
        let suffix = more(1);
        let cut = clean_line(&rows[0], TEXT_MAX.saturating_sub(suffix.chars().count()));
        format!("{}{suffix}", cut.trim_end())
    })
}

fn append_witness_card_fields(fields: &mut Vec<Field>, witness: &LiveElementWitness) {
    // 1. Show enclosing row/ancestor context first (row-shift protection on Destructive/Outward).
    if fields.len() < FIELDS_MAX
        && let Some(row_txt) = witness
            .target_ancestors
            .iter()
            .map(|anc| anc.text.as_str())
            .find(|t| !t.is_empty())
        && !nunchiro_safety::step::contains_luhn_card_number(row_txt)
    {
        fields.push(Field {
            label: "Row".into(),
            value: clean_line(row_txt, TEXT_MAX),
        });
    }
    // 2. Always preserve Selected rows ahead of noisy container fields (showing `(+N more)` when capped).
    let sel_total = witness
        .selected_rows_count
        .unwrap_or(witness.selected_rows.len());
    if (!witness.selected_rows.is_empty() || sel_total > 0) && fields.len() < FIELDS_MAX {
        fields.push(Field {
            label: "Selected".into(),
            value: format_selected_rows_display(
                &witness.selected_rows,
                witness.selected_rows_count,
            ),
        });
    }
    // 3. Warn when container or whole-window scan was incomplete.
    if (witness.container_read.is_incomplete()
        || witness.rest_read.is_incomplete()
        || witness.container_values_complete == Some(false)
        || witness.window_inputs_complete == Some(false))
        && fields.len() < FIELDS_MAX
    {
        fields.push(Field {
            label: "Scan".into(),
            value: "incomplete window read".into(),
        });
    }
    // 4. Prioritize non-empty whole-window text inputs (To/BCC/Subject/Body) ahead of container checkboxes.
    for pass_text_only in [true, false] {
        for wi in &witness.window_inputs {
            if fields.len() >= FIELDS_MAX {
                break;
            }
            if is_text_input_role(&wi.role) != pass_text_only {
                continue;
            }
            if wi.value.is_empty()
                || (!pass_text_only && wi.value.eq_ignore_ascii_case("off"))
                || nunchiro_safety::classify_field_hint(&wi.label, &wi.id, "", false)
                    != nunchiro_safety::FieldPaymentKind::None
                || nunchiro_safety::step::contains_luhn_card_number(&wi.value)
            {
                continue;
            }
            let lbl = if wi.label.is_empty() {
                wi.role.clone()
            } else {
                wi.label.clone()
            };
            if !fields.iter().any(|f| f.label == lbl && f.value == wi.value) {
                fields.push(Field {
                    label: lbl,
                    value: wi.value.clone(),
                });
            }
        }
    }
    // 5. Fill remaining slots with container fields (scrubbing payment hints & Luhn values).
    for f in &witness.fields {
        if fields.len() >= FIELDS_MAX {
            break;
        }
        if f.value.eq_ignore_ascii_case("off")
            || nunchiro_safety::step::has_payment_field_hint(&f.label)
            || nunchiro_safety::step::contains_luhn_card_number(&f.value)
        {
            continue;
        }
        if !fields
            .iter()
            .any(|existing| existing.label == f.label && existing.value == f.value)
        {
            fields.push(f.clone());
        }
    }
}

/// Builds a witnessed Mac-app `OwnerAsk::Step` card bound to the helper's live witness hash.
#[allow(clippy::too_many_arguments)]
pub fn build_step_card(
    session_id: &str,
    bundle_id: &str,
    team_id: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
    witness: &LiveElementWitness,
    state_hash: String,
    note: Option<&str>,
) -> OwnerAsk {
    let fallback_label = match verb {
        HandVerb::Menu { path } => path.join(" ▸ "),
        HandVerb::Select { option, .. } => option.clone(),
        _ => verb.verb_name().to_string(),
    };
    let label = witness.display_label(&fallback_label);
    let summary = verb_summary(verb, &label);
    let hands_witness = HandsStepWitness {
        can_remember: false,
        bundle_id: bundle_id.to_string(),
        team_id: team_id.to_string(),
        app_name: witness.app_name.clone(),
        window_title: (!witness.window_title.is_empty()).then(|| witness.window_title.clone()),
        snapshot_id,
        verb: verb.clone(),
        verb_summary: summary,
        role: (!witness.role.is_empty()).then(|| witness.role.clone()),
        identifier: (!witness.identifier.is_empty()).then(|| witness.identifier.clone()),
        frame_hash: (!witness.frame_hash.is_empty()).then(|| witness.frame_hash.clone()),
        ring_png_id: witness.ring_png_id.clone(),
    };
    // App is rendered once in StepCard's header line (`step.app`), so omit duplicate `App` row here.
    let mut fields: Vec<Field> = Vec::new();
    if let Some(win) = &hands_witness.window_title {
        fields.push(Field {
            label: "Window".into(),
            value: win.clone(),
        });
    }
    if let Some(role) = &hands_witness.role {
        fields.push(Field {
            label: "Control".into(),
            value: format!("{label} ({role})"),
        });
    }
    if let HandVerb::Select { option, .. } = verb {
        fields.push(Field {
            label: "Option".into(),
            value: clean_line(option, TEXT_MAX),
        });
    }
    if let HandVerb::Menu { path } = verb {
        fields.push(Field {
            label: "Menu".into(),
            value: path
                .iter()
                .map(|p| clean_line(p, 40))
                .collect::<Vec<_>>()
                .join(" ▸ "),
        });
    }
    if let HandVerb::SetValue { text, .. } = verb {
        fields.push(Field {
            label: "Value".into(),
            value: clean_line(text, TEXT_MAX),
        });
    }
    append_witness_card_fields(&mut fields, witness);
    let url = hands_witness
        .window_title
        .clone()
        .unwrap_or_else(|| hands_witness.display_app());
    OwnerAsk::Step {
        space: session_id.to_string(),
        verb: crate::browser::Verb::Snapshot {
            full: false,
            tree: false,
        },
        label,
        fields,
        url,
        shot: String::new(),
        state: state_hash,
        note: crate::browser::step::note(note),
        hands: Some(hands_witness),
    }
}

/// Builds a Tier 1 `OwnerAsk::Handoff { reason: Pay }` card for a Mac app (never has a Yes button).
pub fn build_pay_handoff_card(
    session_id: &str,
    bundle_id: &str,
    team_id: &str,
    witness: &LiveElementWitness,
    fallback_label: &str,
) -> OwnerAsk {
    let target = HandsLeaseTarget {
        bundle_id: bundle_id.to_string(),
        team_id: team_id.to_string(),
        app_name: witness.app_name.clone(),
        ..HandsLeaseTarget::default()
    };
    let host = target.display_name();
    OwnerAsk::Handoff {
        space: session_id.to_string(),
        reason: HandoffReason::Pay,
        label: witness.display_label(fallback_label),
        host,
        link: None,
        hands: Some(target),
    }
}

/// Returns `true` when `ask` is a Hands Mac-app `Lease`, `Step`, payment, sign-in hand-off or fill card.
pub fn is_hands_card(ask: &OwnerAsk) -> bool {
    matches!(
        ask,
        OwnerAsk::Step { hands: Some(_), .. }
            | OwnerAsk::Lease { hands: Some(_), .. }
            | OwnerAsk::Handoff { hands: Some(_), .. }
            | OwnerAsk::HandsHandoff { .. }
            | OwnerAsk::HandsFill { .. }
    )
}

/// Whether `session` is resting on an open Hands `Lease`, `Step`, or `Handoff` card (`Wait::OnApproval`).
pub fn waiting(queue: &crate::queue::Queue, session: &str) -> bool {
    queue
        .owner_items()
        .iter()
        .any(|i| i.session_id == session && i.owner.as_ref().is_some_and(is_hands_card))
}

/// Agent-facing waiting text returned when a Hands Lease card is raised.
pub fn told_lease(bundle_id: &str, card_id: &str) -> String {
    format!(
        "OWNER_ASKED: the owner has a Mac-only Lease card ({card_id}) for acting in {bundle_id}. End your turn now; a message brings the answer within {} minutes.",
        STEP_EXPIRE_MS / 60_000
    )
}

/// Agent-facing waiting text returned when a witnessed Hands commit Step card is raised.
pub fn told_step(verb_summary: &str, bundle_id: &str, card_id: &str) -> String {
    format!(
        "OWNER_ASKED: {verb_summary} in {bundle_id} commits, so it was not executed. The owner has a witnessed Step card ({card_id}). End your turn now and do not trigger it another way; a message brings the answer within {} minutes. On a yes Nunchiro runs it once itself and tells you how it went, so do not run it again.",
        STEP_EXPIRE_MS / 60_000
    )
}

/// Agent-facing text returned when a Mac-app payment control triggers Tier 1 Handoff.
pub fn told_pay(app: &str) -> String {
    format!(
        "USER_IN_CONTROL: this control in {app} can move money, so the owner handles payment by hand; Nunchiro presses nothing. Stop app actions now and do not retry."
    )
}
