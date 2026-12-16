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

use crate::browser::step::{FIELDS_MAX, Field, HandoffReason, STEP_EXPIRE_MS, STEP_SPEND_MS};
use crate::queue::OwnerAsk;
use nunchiro_wire::HandVerb;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use witness::TEXT_MAX;

#[derive(Debug, Clone)]
struct ApprovedStep {
    session_id: String,
    bundle_id: String,
    team_id: String,
    verb: HandVerb,
    state_hash: String,
    until_ms: u64,
}

#[derive(Default)]
struct StepBook {
    last_wall_ms: u64,
    approvals: Vec<ApprovedStep>,
}

fn book(home: &Path) -> Arc<Mutex<StepBook>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<StepBook>>>>> = OnceLock::new();
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(key).or_default().clone()
}

fn purge_book(b: &mut StepBook, now_ms: u64) {
    if now_ms < b.last_wall_ms {
        b.approvals.clear();
        b.last_wall_ms = now_ms;
        return;
    }
    b.last_wall_ms = now_ms;
    b.approvals.retain(|a| now_ms < a.until_ms);
}

/// Records a single-use owner approval for one witnessed Mac-app commit Step (expires in
/// `STEP_SPEND_MS`, in-memory only so a core restart clears it fail-closed).
#[allow(clippy::too_many_arguments)]
pub fn approve_step(
    home: &Path,
    session_id: &str,
    bundle_id: &str,
    team_id: &str,
    _snapshot_id: Option<&str>,
    verb: &HandVerb,
    state_hash: &str,
    now_ms: u64,
) {
    let arc = book(home);
    let mut b = arc.lock().unwrap_or_else(|e| e.into_inner());
    purge_book(&mut b, now_ms);
    b.approvals
        .retain(|a| !(a.session_id == session_id && a.bundle_id.eq_ignore_ascii_case(bundle_id)));
    b.approvals.push(ApprovedStep {
        session_id: session_id.to_string(),
        bundle_id: bundle_id.to_string(),
        team_id: team_id.to_string(),
        verb: verb.clone(),
        state_hash: state_hash.to_string(),
        until_ms: now_ms.saturating_add(STEP_SPEND_MS),
    });
}

/// Atomically consumes a matching single-use Step approval for `(session_id, bundle_id, team_id,
/// snapshot_id, verb)` AND invalidates any other unspent approval for `(session_id, bundle_id)`
/// (mirroring `browser::step::grant` so any intervening mutating verb voids prior approvals).
pub fn take_approval(
    home: &Path,
    session_id: &str,
    bundle_id: &str,
    team_id: &str,
    _snapshot_id: Option<&str>,
    verb: &HandVerb,
    now_ms: u64,
) -> Option<String> {
    let arc = book(home);
    let mut b = arc.lock().unwrap_or_else(|e| e.into_inner());
    purge_book(&mut b, now_ms);
    let matched = b
        .approvals
        .iter()
        .position(|a| {
            a.session_id == session_id
                && a.bundle_id.eq_ignore_ascii_case(bundle_id)
                && a.team_id == team_id
                && a.verb == *verb
        })
        .map(|pos| b.approvals.remove(pos).state_hash);
    // Invalidate all remaining unspent approvals for (session_id, bundle_id).
    b.approvals
        .retain(|a| !(a.session_id == session_id && a.bundle_id.eq_ignore_ascii_case(bundle_id)));
    matched
}

/// Returns `true` when `(session_id, bundle_id, team_id)` currently holds a non-expired
/// single-use Step approval (used before off-lock kill-switch re-arming).
pub fn has_live_approval(
    home: &Path,
    session_id: &str,
    bundle_id: &str,
    team_id: &str,
    now_ms: u64,
) -> bool {
    let arc = book(home);
    let mut b = arc.lock().unwrap_or_else(|e| e.into_inner());
    purge_book(&mut b, now_ms);
    b.approvals.iter().any(|a| {
        a.session_id == session_id
            && a.bundle_id.eq_ignore_ascii_case(bundle_id)
            && a.team_id == team_id
    })
}

/// Immediately invalidates all unspent Step approvals for `(session_id, bundle_id)`.
pub fn invalidate_for(home: &Path, session_id: &str, bundle_id: &str) {
    let arc = book(home);
    let mut b = arc.lock().unwrap_or_else(|e| e.into_inner());
    b.approvals.retain(|a| {
        !(a.session_id == session_id && a.bundle_id.eq_ignore_ascii_case(bundle_id.trim()))
    });
}

/// Clears any unspent Step approvals for `session_id` (called on session close).
pub fn end_session(home: &Path, session_id: &str) {
    let arc = book(home);
    let mut b = arc.lock().unwrap_or_else(|e| e.into_inner());
    b.approvals.retain(|a| a.session_id != session_id);
}

/// Clears any unspent Step approvals targeting `bundle_id` (called on `AppRevoke`).
pub fn revoke_bundle(home: &Path, bundle_id: &str) {
    let arc = book(home);
    let mut b = arc.lock().unwrap_or_else(|e| e.into_inner());
    b.approvals
        .retain(|a| !a.bundle_id.eq_ignore_ascii_case(bundle_id.trim()));
}

/// Clears all unspent Step approvals (called on global `LeaseRevoke { lease_id: None }`).
pub fn revoke_all(home: &Path) {
    let arc = book(home);
    let mut b = arc.lock().unwrap_or_else(|e| e.into_inner());
    b.approvals.clear();
}

/// Builds a Mac-only `OwnerAsk::Lease` card for `bundle_id`.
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
        app_name: app_name
            .map(|n| clean_line(&n, TEXT_MAX))
            .filter(|n| !n.is_empty()),
    };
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
        let cut = clean_line(&rows[0], TEXT_MAX - suffix.chars().count());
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

/// Returns `true` when `ask` is a Hands Mac-app `Lease`, `Step`, or `Handoff` card.
pub fn is_hands_card(ask: &OwnerAsk) -> bool {
    matches!(
        ask,
        OwnerAsk::Step { hands: Some(_), .. }
            | OwnerAsk::Lease { hands: Some(_), .. }
            | OwnerAsk::Handoff { hands: Some(_), .. }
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
        "OWNER_ASKED: {verb_summary} in {bundle_id} commits, so it was not executed. The owner has a witnessed Step card ({card_id}). End your turn now and do not trigger it another way; a message brings the answer within {} minutes. After a yes, run the same verb once while the UI is unchanged.",
        STEP_EXPIRE_MS / 60_000
    )
}

/// Agent-facing text returned when a Mac-app payment control triggers Tier 1 Handoff.
pub fn told_pay(app: &str) -> String {
    format!(
        "USER_IN_CONTROL: this control in {app} can move money, so the owner handles payment by hand; Nunchiro presses nothing. Stop app actions now and do not retry."
    )
}
