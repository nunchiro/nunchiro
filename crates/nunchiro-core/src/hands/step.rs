//! Witnessed Mac-app Hands `Step`, `Lease`, and `Pay` hand-off state and card builders.
//!
//! Lives in L2 (`domains`) with zero imports from `sessions` (L3): `sessions` calls down into
//! this module to apply owner answers, expire 30-minute cards, and clear state on session close.
use crate::browser::step::{FIELDS_MAX, Field, HandoffReason, STEP_EXPIRE_MS, STEP_SPEND_MS};
use crate::queue::OwnerAsk;
use nunchiro_wire::HandVerb;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const TEXT_MAX: usize = 200;

/// Metadata identifying a Mac app on a Hands `Lease` or `Pay` `Handoff` card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct HandsLeaseTarget {
    pub bundle_id: String,
    pub team_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
}

impl HandsLeaseTarget {
    pub fn display_name(&self) -> String {
        match self.app_name.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(name) if !name.eq_ignore_ascii_case(&self.bundle_id) => {
                format!("{name} ({})", self.bundle_id)
            }
            _ => self.bundle_id.clone(),
        }
    }
}

/// Witnessed Mac-app control metadata attached to an `OwnerAsk::Step` card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct HandsStepWitness {
    pub bundle_id: String,
    pub team_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    pub verb: HandVerb,
    pub verb_summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring_png_id: Option<String>,
}

impl HandsStepWitness {
    pub fn display_app(&self) -> String {
        match self.app_name.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(name) if !name.eq_ignore_ascii_case(&self.bundle_id) => {
                format!("{name} ({})", self.bundle_id)
            }
            _ => self.bundle_id.clone(),
        }
    }
}

/// Live element/menu witness returned by the helper's read-only pre-check before execution.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveElementWitness {
    pub app_name: Option<String>,
    pub window_title: String,
    pub role: String,
    pub title: String,
    pub label: String,
    pub description: String,
    pub identifier: String,
    pub frame_hash: String,
    pub is_default_button: bool,
    pub pay_context: bool,
    pub truncated: bool,
    pub window_state_hash: String,
    pub fields: Vec<Field>,
    pub option_title: String,
    pub option_label: String,
    pub option_description: String,
    pub option_identifier: String,
    pub helper_witness_hash: Option<String>,
    pub element_ring: Option<super::witness::ElementRing>,
    pub ring_png_id: Option<String>,
}

impl LiveElementWitness {
    /// Extracts clean witness metadata from a helper read-only pre-check JSON reply.
    pub fn from_helper_json(data: &Value) -> Self {
        let s = |k: &str| {
            data.get(k)
                .and_then(Value::as_str)
                .map(|v| clean_line(v, TEXT_MAX))
                .unwrap_or_default()
        };
        let title = s("title");
        let description = s("description");
        let identifier = s("identifier");
        let raw_label = s("label");
        let label = if !raw_label.is_empty() {
            raw_label
        } else if !title.is_empty() {
            title.clone()
        } else if !description.is_empty() {
            description.clone()
        } else {
            identifier.clone()
        };
        let window_title = {
            let wt = s("window_title");
            if wt.is_empty() { s("window") } else { wt }
        };
        let app_name = {
            let an = s("app_name");
            (!an.is_empty()).then_some(an)
        };
        let helper_witness_hash = data
            .get("witness_hash")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .map(String::from);
        let fields = data
            .get("fields")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|row| {
                        let lbl = row
                            .get("label")
                            .and_then(Value::as_str)
                            .map(|v| clean_line(v, TEXT_MAX))
                            .unwrap_or_default();
                        let val = row
                            .get("value")
                            .and_then(Value::as_str)
                            .map(|v| clean_line(v, TEXT_MAX))
                            .unwrap_or_default();
                        if lbl.is_empty() && val.is_empty() {
                            return None;
                        }
                        if nunchiro_safety::step::has_payment_field_hint(&lbl) {
                            return None;
                        }
                        Some(Field {
                            label: lbl,
                            value: val,
                        })
                    })
                    .take(FIELDS_MAX)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            app_name,
            window_title,
            role: s("role"),
            title,
            label,
            description,
            identifier,
            frame_hash: s("frame_hash"),
            is_default_button: data
                .get("is_default_button")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            pay_context: data
                .get("pay_context")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            truncated: data
                .get("truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            window_state_hash: s("window_state_hash"),
            fields,
            option_title: s("option_title"),
            option_label: s("option_label"),
            option_description: s("option_description"),
            option_identifier: s("option_identifier"),
            helper_witness_hash,
            element_ring: data
                .get("element_ring")
                .and_then(super::witness::ElementRing::from_json),
            ring_png_id: None,
        }
    }

    pub fn display_label(&self, fallback: &str) -> String {
        if !self.label.is_empty() {
            self.label.clone()
        } else if !self.title.is_empty() {
            self.title.clone()
        } else {
            clean_line(fallback, TEXT_MAX)
        }
    }
}

/// Cleans one display line, stripping hidden/bidi and control characters.
pub fn clean_line(raw: &str, max: usize) -> String {
    let flat: String = raw
        .chars()
        .filter(|c| !crate::board::rights::hidden(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    flat.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// Computes the canonical 64-hex SHA-256 witness state hash binding a Mac-app Step card to the
/// live app identity, snapshot, verb, and element witness metadata.
pub fn witness_state_hash(
    bundle_id: &str,
    team_id: &str,
    snapshot_id: Option<&str>,
    verb: &HandVerb,
    witness: &LiveElementWitness,
) -> String {
    let verb_json = serde_json::to_string(verb).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(b"hands-step-v2\0");
    for part in [
        bundle_id.trim().to_ascii_lowercase().as_str(),
        team_id.trim(),
        snapshot_id.unwrap_or(""),
        verb_json.as_str(),
        witness.role.as_str(),
        witness.title.as_str(),
        witness.label.as_str(),
        witness.description.as_str(),
        witness.identifier.as_str(),
        witness.frame_hash.as_str(),
        witness.window_title.as_str(),
        if witness.is_default_button { "1" } else { "0" },
        if witness.pay_context { "1" } else { "0" },
        if witness.truncated { "1" } else { "0" },
        witness.window_state_hash.as_str(),
        witness.option_title.as_str(),
        witness.option_label.as_str(),
        witness.option_description.as_str(),
        witness.option_identifier.as_str(),
        witness.helper_witness_hash.as_deref().unwrap_or(""),
    ] {
        h.update(part.as_bytes());
        h.update([0]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Human-readable verb summary shown on a witnessed Mac-app Step card.
pub fn verb_summary(verb: &HandVerb, label: &str) -> String {
    let clean = clean_line(label, 80);
    match verb {
        HandVerb::Press { index } => {
            if clean.is_empty() {
                format!("press [{index}]")
            } else {
                format!("press “{clean}” [{index}]")
            }
        }
        HandVerb::Select { index, option } => {
            let opt = clean_line(option, 60);
            if clean.is_empty() {
                format!("select “{opt}” on [{index}]")
            } else {
                format!("select “{opt}” in “{clean}”")
            }
        }
        HandVerb::Menu { path } => {
            let joined = path
                .iter()
                .map(|p| clean_line(p, 40))
                .collect::<Vec<_>>()
                .join(" ▸ ");
            format!("choose menu “{joined}”")
        }
        HandVerb::SetValue { index, .. } => {
            if clean.is_empty() {
                format!("set value on [{index}]")
            } else {
                format!("set value in “{clean}”")
            }
        }
        other => other.verb_name().to_string(),
    }
}

/// Core-authored sentence for `OwnerAsk::Step` when `hands` is `Some`.
pub fn step_text(witness: &HandsStepWitness) -> String {
    format!(
        "let the bot {} in {}",
        witness.verb_summary,
        witness.display_app()
    )
}

#[derive(Debug, Clone)]
struct ApprovedStep {
    session_id: String,
    bundle_id: String,
    team_id: String,
    snapshot_id: Option<String>,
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
    snapshot_id: Option<&str>,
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
        snapshot_id: snapshot_id.map(String::from),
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
    snapshot_id: Option<&str>,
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
                && a.snapshot_id.as_deref() == snapshot_id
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
    for f in &witness.fields {
        if fields.len() >= FIELDS_MAX {
            break;
        }
        if nunchiro_safety::step::has_payment_field_hint(&f.label) {
            continue;
        }
        fields.push(f.clone());
    }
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
