//! Witness types, pre-check JSON parsing, and canonical state hashing for Mac-app Hands cards.
use crate::browser::step::{FIELDS_MAX, Field};
use nunchiro_wire::HandVerb;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub(super) const TEXT_MAX: usize = 200;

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
    pub element_ring: Option<crate::hands::witness::ElementRing>,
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
                .and_then(crate::hands::witness::ElementRing::from_json),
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
