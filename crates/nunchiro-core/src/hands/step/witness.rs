//! Witness types, pre-check JSON parsing, and canonical v3 state hashing for Mac-app Hands cards.
use crate::browser::step::{FIELDS_MAX, Field};
use nunchiro_safety::{
    CommitKind, FieldPaymentKind, HandsClass, PaymentEvidence, ScopeRead, classify_field_hint,
    has_money_amount, is_wallet_button_text, record_field_hint, step::contains_luhn_card_number,
};
use nunchiro_vocab::HandsProfile;
use nunchiro_wire::HandVerb;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub(super) const TEXT_MAX: usize = 200;

/// Metadata identifying a Mac app on a Hands `Lease` or `Pay` `Handoff` card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct HandsLeaseTarget {
    pub bundle_id: String,
    pub team_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    /// Who signed the app, for the owner's eyes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker: Option<String>,
    /// The app is not on the owner's list yet: a Yes puts it there and gives the lease.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_use: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub electron: bool,
    /// The app holds the owner's personal data, and the card says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub personal: bool,
    /// How the card's "Read window text" box starts. The owner's click decides.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wants_read: bool,
    /// The limits the card shows. A Yes never gives more, also when the owner raised the app's profile meanwhile.
    #[serde(default, skip_serializing_if = "is_careful")]
    pub profile: HandsProfile,
}

fn is_careful(profile: &HandsProfile) -> bool {
    *profile == HandsProfile::Careful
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
    /// The card may offer "Remember this button". What the owner ticks is judged again on the live control.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_remember: bool,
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

/// One ordered editable field entry reported in v3 container or whole-window facts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditableFieldValue {
    pub role: String,
    pub label: String,
    pub id: String,
    pub value: String,
    pub value_sha256: String,
}

/// One row/cell/list-item ancestor entry reported in v3 facts (both cleaned display preview and
/// raw salted SHA-256 digest for row-shift protection across the full target-to-window chain).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TargetAncestor {
    pub role: String,
    pub identifier: String,
    pub text: String,
    pub text_sha256: String,
}

/// Live element/menu witness returned by the helper's read-only pre-check before execution.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveElementWitness {
    pub app_name: Option<String>,
    pub pid_start_stamp: String,
    pub window_title: String,
    pub role: String,
    pub subrole: String,
    pub title: String,
    pub label: String,
    pub linked_label: String,
    pub description: String,
    pub identifier: String,
    pub parent_role: String,
    pub parent_subrole: String,
    pub action_id: String,
    pub shortcut_char: String,
    pub shortcut_mods: Option<u32>,
    pub frame_hash: String,
    pub is_default_button: bool,
    pub is_cancel_button: bool,
    pub is_close_button: bool,
    pub window_edited: bool,
    pub target_value_luhn: bool,
    pub in_web_content: bool,
    pub link_same_origin: Option<bool>,
    pub link_has_query: Option<bool>,
    pub link_url: Option<String>,
    pub link_is_fragment_only: Option<bool>,
    pub link_page_url: Option<String>,
    pub origin_outer: String,
    pub origin_inner: String,
    pub screen_on_console: Option<bool>,
    pub screen_locked: Option<bool>,
    pub container_role: String,
    pub container_subrole: String,
    pub container_title: String,
    pub container_path: Vec<(String, String)>,
    pub target_ancestors: Vec<TargetAncestor>,
    pub container_read: ScopeRead,
    pub container_payment: PaymentEvidence,
    pub container_buttons: Vec<String>,
    pub container_default_button: String,
    pub container_editable_values: Vec<EditableFieldValue>,
    pub container_values_sha256: String,
    pub container_values_count: Option<usize>,
    pub container_values_complete: Option<bool>,
    pub rest_read: ScopeRead,
    pub rest_payment: PaymentEvidence,
    /// A password field is in the window: what a button does there is not for a standing yes.
    pub secure_field: bool,
    pub dialog: Option<bool>,
    pub guide_window: Option<u32>,
    pub guide_pid: Option<i32>,
    pub window_inputs: Vec<EditableFieldValue>,
    pub window_inputs_sha256: String,
    pub window_inputs_complete: Option<bool>,
    pub selected_rows: Vec<String>,
    pub selected_rows_count: Option<usize>,
    pub selected_rows_sha256: String,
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

impl Default for LiveElementWitness {
    fn default() -> Self {
        Self {
            app_name: None,
            pid_start_stamp: String::new(),
            window_title: String::new(),
            role: String::new(),
            subrole: String::new(),
            title: String::new(),
            label: String::new(),
            linked_label: String::new(),
            description: String::new(),
            identifier: String::new(),
            parent_role: String::new(),
            parent_subrole: String::new(),
            action_id: String::new(),
            shortcut_char: String::new(),
            shortcut_mods: None,
            frame_hash: String::new(),
            is_default_button: false,
            is_cancel_button: false,
            is_close_button: false,
            window_edited: false,
            target_value_luhn: false,
            in_web_content: false,
            link_same_origin: None,
            link_has_query: None,
            link_url: None,
            link_is_fragment_only: None,
            link_page_url: None,
            origin_outer: String::new(),
            origin_inner: String::new(),
            screen_on_console: None,
            screen_locked: None,
            container_role: String::new(),
            container_subrole: String::new(),
            container_title: String::new(),
            container_path: Vec::new(),
            target_ancestors: Vec::new(),
            container_read: ScopeRead::Unread,
            container_payment: PaymentEvidence::default(),
            container_buttons: Vec::new(),
            container_default_button: String::new(),
            container_editable_values: Vec::new(),
            container_values_sha256: String::new(),
            container_values_count: None,
            container_values_complete: None,
            rest_read: ScopeRead::Unread,
            rest_payment: PaymentEvidence::default(),
            secure_field: false,
            dialog: None,
            guide_window: None,
            guide_pid: None,
            window_inputs: Vec::new(),
            window_inputs_sha256: String::new(),
            window_inputs_complete: None,
            selected_rows: Vec::new(),
            selected_rows_count: None,
            selected_rows_sha256: String::new(),
            window_state_hash: String::new(),
            fields: Vec::new(),
            option_title: String::new(),
            option_label: String::new(),
            option_description: String::new(),
            option_identifier: String::new(),
            helper_witness_hash: None,
            element_ring: None,
            ring_png_id: None,
        }
    }
}

fn parse_scope_read(raw: Option<&str>) -> ScopeRead {
    match raw {
        Some("complete") => ScopeRead::Complete,
        Some("partial") => ScopeRead::Partial,
        _ => ScopeRead::Unread,
    }
}

/// Returns `true` when a hint is a password field.
fn parse_field_hints(arr: &[Value], out: &mut PaymentEvidence) -> bool {
    for row in arr {
        let lbl = row.get("label").and_then(Value::as_str).unwrap_or("");
        let id = row.get("id").and_then(Value::as_str).unwrap_or("");
        let ph = row.get("placeholder").and_then(Value::as_str).unwrap_or("");
        let luhn = row.get("luhn").and_then(Value::as_bool).unwrap_or(false);
        record_field_hint(out, lbl, id, ph, luhn);
    }
    arr.iter()
        .any(|row| row.get("secure").and_then(Value::as_bool) == Some(true))
}

fn parse_editable_values(arr: &[Value]) -> Vec<EditableFieldValue> {
    arr.iter()
        .take(64)
        .map(|row| EditableFieldValue {
            role: row
                .get("role")
                .and_then(Value::as_str)
                .map(|v| clean_line(v, 80))
                .unwrap_or_default(),
            label: row
                .get("label")
                .and_then(Value::as_str)
                .map(|v| clean_line(v, TEXT_MAX))
                .unwrap_or_default(),
            id: row
                .get("id")
                .and_then(Value::as_str)
                .map(|v| clean_line(v, 120))
                .unwrap_or_default(),
            value: row
                .get("value")
                .and_then(Value::as_str)
                .map(|v| clean_line(v, TEXT_MAX))
                .unwrap_or_default(),
            value_sha256: row
                .get("value_sha256")
                .and_then(Value::as_str)
                .map(|v| clean_line(v, 128))
                .unwrap_or_default(),
        })
        .collect()
}

fn parse_v3_container(
    container: &serde_json::Map<String, Value>,
    witness: &mut LiveElementWitness,
) {
    witness.container_role = container
        .get("role")
        .and_then(Value::as_str)
        .map(|v| clean_line(v, 80))
        .unwrap_or_default();
    witness.container_subrole = container
        .get("subrole")
        .and_then(Value::as_str)
        .map(|v| clean_line(v, 80))
        .unwrap_or_default();
    witness.container_title = container
        .get("title")
        .and_then(Value::as_str)
        .map(|v| clean_line(v, TEXT_MAX))
        .unwrap_or_default();
    if let Some(path) = container.get("path").and_then(Value::as_array) {
        witness.container_path = path
            .iter()
            .take(48)
            .map(|seg| {
                let r = seg
                    .get("role")
                    .and_then(Value::as_str)
                    .map(|v| clean_line(v, 80))
                    .unwrap_or_default();
                let id = seg
                    .get("identifier")
                    .and_then(Value::as_str)
                    .map(|v| clean_line(v, 120))
                    .unwrap_or_default();
                (r, id)
            })
            .collect();
    }
    witness.container_read = parse_scope_read(container.get("read").and_then(Value::as_str));
    if let Some(hints) = container.get("field_hints").and_then(Value::as_array) {
        witness.secure_field |= parse_field_hints(hints, &mut witness.container_payment);
    } else {
        // Missing risk fact degrades container read to Unread (fail-closed).
        witness.container_read = ScopeRead::Unread;
    }
    if container.get("amount").and_then(Value::as_bool) == Some(true) {
        witness.container_payment.amount = true;
    }
    if let Some(texts) = container.get("texts").and_then(Value::as_array) {
        for t in texts.iter().filter_map(Value::as_str) {
            if has_money_amount(t) {
                witness.container_payment.amount = true;
            }
            if is_wallet_button_text(t) {
                witness.container_payment.wallet_button = true;
            }
        }
    } else {
        // Missing `texts` risk fact degrades container read to Unread (fail-closed).
        witness.container_read = ScopeRead::Unread;
    }
    if let Some(btns) = container.get("buttons").and_then(Value::as_array) {
        witness.container_buttons = btns
            .iter()
            .filter_map(Value::as_str)
            .take(80)
            .map(|v| clean_line(v, TEXT_MAX))
            .collect();
        for b in &witness.container_buttons {
            if has_money_amount(b) {
                witness.container_payment.amount = true;
            }
            if is_wallet_button_text(b) {
                witness.container_payment.wallet_button = true;
            }
        }
    } else {
        // Missing `buttons` risk fact degrades container read to Unread (fail-closed).
        witness.container_read = ScopeRead::Unread;
    }
    witness.container_default_button = container
        .get("default_button")
        .and_then(Value::as_str)
        .map(|v| clean_line(v, TEXT_MAX))
        .unwrap_or_default();
    if let Some(vals) = container.get("editable_values").and_then(Value::as_array) {
        witness.container_editable_values = parse_editable_values(vals);
    }
    if let Some(sha) = container.get("values_sha256").and_then(Value::as_str) {
        witness.container_values_sha256 = clean_line(sha, 128);
    }
    witness.container_values_count = container
        .get("values_count")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    witness.container_values_complete = container.get("values_complete").and_then(Value::as_bool);
    if witness.container_values_complete == Some(false)
        && witness.container_read == ScopeRead::Complete
    {
        witness.container_read = ScopeRead::Partial;
    }
}

fn parse_v3_scopes(data: &Value, witness: &mut LiveElementWitness) {
    if let Some(container) = data.get("container").and_then(Value::as_object) {
        parse_v3_container(container, witness);
        // Critical top-level boolean risk facts MUST be explicitly present in v3 payloads;
        // omitting any of them degrades Complete -> Partial and fails closed on `window_edited`.
        let opt_bool = |k: &str| data.get(k).and_then(Value::as_bool);
        let edited_opt = opt_bool("window_edited");
        let default_opt = opt_bool("is_default_button");
        let web_opt = opt_bool("in_web_content");
        let luhn_opt = opt_bool("target_value_luhn");
        if edited_opt.is_none() {
            witness.window_edited = true;
        }
        if (edited_opt.is_none()
            || default_opt.is_none()
            || web_opt.is_none()
            || luhn_opt.is_none())
            && witness.container_read == ScopeRead::Complete
        {
            witness.container_read = ScopeRead::Partial;
        }
        if let Some(rest) = data.get("rest").and_then(Value::as_object) {
            witness.rest_read = parse_scope_read(rest.get("read").and_then(Value::as_str));
            if let Some(hints) = rest.get("field_hints").and_then(Value::as_array) {
                witness.secure_field |= parse_field_hints(hints, &mut witness.rest_payment);
            } else {
                witness.rest_read = ScopeRead::Unread;
            }
        } else {
            witness.rest_read = ScopeRead::Unread;
        }
        return;
    }

    // Legacy v2 witness JSON (no `container` object): BOTH `pay_context` and `truncated`
    // must be explicitly present, or the risk facts stay `Unread` (fail-closed, never Safe).
    let pay_ctx = data.get("pay_context").and_then(Value::as_bool);
    let trunc = data.get("truncated").and_then(Value::as_bool);
    match (pay_ctx, trunc) {
        (Some(pay), Some(t)) => {
            if pay {
                witness.container_payment.card_number = true;
            }
            let read = if t {
                ScopeRead::Partial
            } else {
                ScopeRead::Complete
            };
            witness.container_read = read;
            witness.rest_read = read;
        }
        (Some(true), None) => {
            witness.container_payment.card_number = true;
            witness.container_read = ScopeRead::Unread;
            witness.rest_read = ScopeRead::Unread;
        }
        _ => {
            witness.container_read = ScopeRead::Unread;
            witness.rest_read = ScopeRead::Unread;
        }
    }
}

fn populate_structured_meta(data: &Value, witness: &mut LiveElementWitness) {
    if let Some(sc) = data.get("shortcut").and_then(Value::as_object) {
        witness.shortcut_char = sc
            .get("char")
            .and_then(Value::as_str)
            .map(|v| clean_line(v, 8))
            .unwrap_or_default();
        witness.shortcut_mods = sc.get("mods").and_then(Value::as_u64).map(|m| m as u32);
    }
    if let Some(lk) = data.get("link").and_then(Value::as_object) {
        witness.link_same_origin = lk.get("same_origin").and_then(Value::as_bool);
        witness.link_has_query = lk.get("has_query").and_then(Value::as_bool);
        witness.link_url = lk
            .get("url")
            .and_then(Value::as_str)
            .map(|v| clean_line(v, 500));
        witness.link_is_fragment_only = lk.get("is_fragment_only").and_then(Value::as_bool);
        witness.link_page_url = lk
            .get("page_url")
            .and_then(Value::as_str)
            .map(|v| clean_line(v, 500));
    }
    if let Some(orig) = data.get("origin").and_then(Value::as_object) {
        witness.origin_outer = orig
            .get("outer")
            .and_then(Value::as_str)
            .map(|v| clean_line(v, 500))
            .unwrap_or_default();
        witness.origin_inner = orig
            .get("inner")
            .and_then(Value::as_str)
            .map(|v| clean_line(v, 500))
            .unwrap_or_default();
    }
    if let Some(ss) = data.get("screen_state").and_then(Value::as_object) {
        witness.screen_on_console = ss.get("on_console").and_then(Value::as_bool);
        witness.screen_locked = ss.get("screen_locked").and_then(Value::as_bool);
    }
    if let Some(arr) = data.get("target_ancestors").and_then(Value::as_array) {
        witness.target_ancestors = arr
            .iter()
            .take(32)
            .map(|row| TargetAncestor {
                role: row
                    .get("role")
                    .and_then(Value::as_str)
                    .map(|v| clean_line(v, 80))
                    .unwrap_or_default(),
                identifier: row
                    .get("identifier")
                    .and_then(Value::as_str)
                    .map(|v| clean_line(v, 120))
                    .unwrap_or_default(),
                text: row
                    .get("text")
                    .and_then(Value::as_str)
                    .map(|v| clean_line(v, TEXT_MAX))
                    .unwrap_or_default(),
                text_sha256: row
                    .get("text_sha256")
                    .and_then(Value::as_str)
                    .map(|v| clean_line(v, 128))
                    .unwrap_or_default(),
            })
            .collect();
    }
    if let Some(arr) = data.get("window_inputs").and_then(Value::as_array) {
        witness.window_inputs = parse_editable_values(arr);
    }
    if let Some(sha) = data.get("window_inputs_sha256").and_then(Value::as_str) {
        witness.window_inputs_sha256 = clean_line(sha, 128);
    }
    witness.window_inputs_complete = data.get("window_inputs_complete").and_then(Value::as_bool);
    if let Some(arr) = data.get("selected_rows").and_then(Value::as_array) {
        witness.selected_rows = arr
            .iter()
            .filter_map(Value::as_str)
            .take(40)
            .map(|v| clean_line(v, TEXT_MAX))
            .collect();
    }
    witness.selected_rows_count = data
        .get("selected_rows_count")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    if let Some(sha) = data.get("selected_rows_sha256").and_then(Value::as_str) {
        witness.selected_rows_sha256 = clean_line(sha, 128);
    }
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
        let b = |k: &str| data.get(k).and_then(Value::as_bool).unwrap_or(false);
        let title = s("title");
        let description = s("description");
        let identifier = s("identifier");
        let linked_label = s("linked_label");
        let raw_label = s("label");
        let label = [
            raw_label.as_str(),
            title.as_str(),
            linked_label.as_str(),
            description.as_str(),
            identifier.as_str(),
        ]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_string();
        let wt = s("window_title");
        let window_title = if wt.is_empty() { s("window") } else { wt };
        let an = s("app_name");
        let mut witness = Self {
            app_name: (!an.is_empty()).then_some(an),
            pid_start_stamp: s("pid_start_stamp"),
            window_title,
            role: s("role"),
            subrole: s("subrole"),
            title,
            label,
            linked_label,
            description,
            identifier,
            parent_role: s("parent_role"),
            parent_subrole: s("parent_subrole"),
            action_id: s("ax_action_id"),
            frame_hash: s("frame_hash"),
            is_default_button: b("is_default_button"),
            is_cancel_button: b("is_cancel_button"),
            is_close_button: b("is_close_button"),
            window_edited: b("window_edited"),
            target_value_luhn: b("target_value_luhn"),
            in_web_content: b("in_web_content"),
            secure_field: b("secure_field"),
            dialog: data["dialog"].as_bool(),
            guide_window: data["guide_window"]
                .as_u64()
                .and_then(|v| v.try_into().ok()),
            guide_pid: data["guide_pid"].as_i64().and_then(|v| v.try_into().ok()),
            window_state_hash: s("window_state_hash"),
            fields: parse_display_fields(data),
            option_title: s("option_title"),
            option_label: s("option_label"),
            option_description: s("option_description"),
            option_identifier: s("option_identifier"),
            helper_witness_hash: data
                .get("witness_hash")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|h| !h.is_empty())
                .map(String::from),
            element_ring: data
                .get("element_ring")
                .and_then(crate::hands::witness::ElementRing::from_json),
            ..Default::default()
        };
        populate_structured_meta(data, &mut witness);
        parse_v3_scopes(data, &mut witness);
        witness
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

fn parse_display_fields(data: &Value) -> Vec<Field> {
    data.get("fields")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|row| {
                    let lbl = row
                        .get("label")
                        .and_then(Value::as_str)
                        .map(|v| clean_line(v, TEXT_MAX))
                        .unwrap_or_default();
                    let id = row
                        .get("id")
                        .and_then(Value::as_str)
                        .map(|v| clean_line(v, 120))
                        .unwrap_or_default();
                    let ph = row
                        .get("placeholder")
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
                    if classify_field_hint(&lbl, &id, &ph, false) != FieldPaymentKind::None
                        || contains_luhn_card_number(&val)
                    {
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
        .unwrap_or_default()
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

/// Strips leading/trailing unread badge counts such as `(3) Slack`, `[12] Mail`, `Inbox (4)`,
/// or `Mail — 2 unread` so benign unread counter updates do not void an open Step approval.
pub fn strip_unread_count(title: &str) -> String {
    let mut s = title.trim();
    // Strip leading "(N) " or "[N] ".
    loop {
        let stripped = if let Some(rest) = s.strip_prefix('(')
            && let Some(end) = rest.find(')')
            && !rest[..end].is_empty()
            && rest[..end].bytes().all(|b| b.is_ascii_digit())
        {
            Some(rest[end + 1..].trim_start())
        } else if let Some(rest) = s.strip_prefix('[')
            && let Some(end) = rest.find(']')
            && !rest[..end].is_empty()
            && rest[..end].bytes().all(|b| b.is_ascii_digit())
        {
            Some(rest[end + 1..].trim_start())
        } else {
            None
        };
        match stripped {
            Some(next) if !next.is_empty() => s = next,
            _ => break,
        }
    }
    // Strip trailing " (N)" or " [N]".
    loop {
        let stripped = if let Some(prefix) = s.strip_suffix(')')
            && let Some(open) = prefix.rfind('(')
            && !prefix[open + 1..].is_empty()
            && prefix[open + 1..].bytes().all(|b| b.is_ascii_digit())
        {
            Some(prefix[..open].trim_end())
        } else if let Some(prefix) = s.strip_suffix(']')
            && let Some(open) = prefix.rfind('[')
            && !prefix[open + 1..].is_empty()
            && prefix[open + 1..].bytes().all(|b| b.is_ascii_digit())
        {
            Some(prefix[..open].trim_end())
        } else {
            None
        };
        match stripped {
            Some(next) if !next.is_empty() => s = next,
            _ => break,
        }
    }
    // Strip trailing " — N unread" / " - N unread" (case-insensitive).
    let lower = s.to_ascii_lowercase();
    if let Some(pos) = lower.rfind(" unread")
        && pos + " unread".len() == lower.len()
    {
        let before = s[..pos].trim_end();
        let num_start = before
            .char_indices()
            .rev()
            .find(|&(_, c)| !c.is_ascii_digit())
            .map_or(0, |(i, c)| i + c.len_utf8());
        if num_start < before.len() {
            let head = before[..num_start]
                .trim_end()
                .trim_end_matches(['—', '–', '-', ':'])
                .trim_end();
            if !head.is_empty() {
                s = head;
            }
        }
    }
    s.to_string()
}

fn update_part(h: &mut Sha256, part: &str) {
    h.update(part.as_bytes());
    h.update([0]);
}

fn hash_whole_window_parts(h: &mut Sha256, witness: &LiveElementWitness) {
    let rest_tag = match witness.rest_read {
        ScopeRead::Complete => "complete",
        ScopeRead::Partial => "partial",
        ScopeRead::Unread => "unread",
    };
    update_part(h, "rr");
    update_part(h, rest_tag);
    if let Some(done) = witness.window_inputs_complete {
        update_part(h, if done { "wic:1" } else { "wic:0" });
    }
    if !witness.window_inputs_sha256.is_empty() {
        update_part(h, "wis");
        update_part(h, &witness.window_inputs_sha256);
    }
    for wi in &witness.window_inputs {
        update_part(h, "wi");
        update_part(h, &wi.id);
        update_part(h, &wi.label);
        let val_binding = if !wi.value_sha256.is_empty() {
            wi.value_sha256.as_str()
        } else {
            wi.value.as_str()
        };
        update_part(h, val_binding);
    }
    if !witness.selected_rows_sha256.is_empty() {
        update_part(h, "srs");
        update_part(h, &witness.selected_rows_sha256);
    }
    if let Some(cnt) = witness.selected_rows_count {
        update_part(h, "src");
        update_part(h, &cnt.to_string());
    }
    for sr in &witness.selected_rows {
        update_part(h, "sr");
        update_part(h, sr);
    }
}

/// Computes the canonical 64-hex SHA-256 `hands-step-v3\0` witness state hash.
///
/// Binds app identity + PID start stamp, verb + args, control metadata, container path + editable
/// values + buttons, unread-count-stripped window title, and web origin. For `Outward` and
/// `Destructive` commits, ALSO binds whole-window editable inputs and selected rows.
/// Excludes unrelated outside static text, `snapshot_id`, and frame rect.
pub fn witness_state_hash_for_class(
    bundle_id: &str,
    team_id: &str,
    verb: &HandVerb,
    witness: &LiveElementWitness,
    class: Option<HandsClass>,
) -> String {
    let verb_json = serde_json::to_string(verb).unwrap_or_default();
    let stripped_title = strip_unread_count(&witness.window_title);
    let mut h = Sha256::new();
    h.update(b"hands-step-v3\0");
    for part in [
        bundle_id.trim().to_ascii_lowercase().as_str(),
        team_id.trim(),
        witness.pid_start_stamp.as_str(),
        verb_json.as_str(),
        witness.role.as_str(),
        witness.subrole.as_str(),
        witness.identifier.as_str(),
        witness.title.as_str(),
        witness.label.as_str(),
        witness.linked_label.as_str(),
        witness.description.as_str(),
        if witness.is_default_button { "1" } else { "0" },
        witness.container_role.as_str(),
        witness.container_subrole.as_str(),
        witness.container_title.as_str(),
        stripped_title.as_str(),
        witness.origin_outer.as_str(),
        witness.origin_inner.as_str(),
        witness.option_title.as_str(),
        witness.option_label.as_str(),
        witness.option_description.as_str(),
        witness.option_identifier.as_str(),
    ] {
        update_part(&mut h, part);
    }
    for (r, id) in &witness.container_path {
        update_part(&mut h, "cp");
        update_part(&mut h, r);
        update_part(&mut h, id);
    }
    // Always bind row/cell/list-item ancestors across the full target-to-window chain (using raw
    // digest when present so row-shift protection covers every Commit kind and redacted rows).
    for anc in &witness.target_ancestors {
        update_part(&mut h, "ta");
        update_part(&mut h, &anc.role);
        update_part(&mut h, &anc.identifier);
        let row_binding = if !anc.text_sha256.is_empty() {
            anc.text_sha256.as_str()
        } else {
            anc.text.as_str()
        };
        update_part(&mut h, row_binding);
    }
    // Always bind the uncapped container values digest/count/completeness so field #65+ is bound
    // even for Commit(Local) and Commit(Unknown).
    if !witness.container_values_sha256.is_empty() {
        update_part(&mut h, "cvs");
        update_part(&mut h, &witness.container_values_sha256);
    }
    if let Some(cnt) = witness.container_values_count {
        update_part(&mut h, "cvc");
        update_part(&mut h, &cnt.to_string());
    }
    if let Some(done) = witness.container_values_complete {
        update_part(&mut h, if done { "cvok:1" } else { "cvok:0" });
    }
    for ev in &witness.container_editable_values {
        update_part(&mut h, "cv");
        update_part(&mut h, &ev.role);
        update_part(&mut h, &ev.id);
        update_part(&mut h, &ev.label);
        let val_binding = if !ev.value_sha256.is_empty() {
            ev.value_sha256.as_str()
        } else {
            ev.value.as_str()
        };
        update_part(&mut h, val_binding);
    }
    for btn in &witness.container_buttons {
        update_part(&mut h, "cb");
        update_part(&mut h, btn);
    }
    // Legacy v2 witnesses without v3 `container_editable_values` still bind display `fields` and `window_state_hash`.
    if witness.container_editable_values.is_empty() && witness.window_inputs.is_empty() {
        update_part(&mut h, witness.window_state_hash.as_str());
        for f in &witness.fields {
            update_part(&mut h, "lf");
            update_part(&mut h, &f.label);
            update_part(&mut h, &f.value);
        }
    }
    let cover_whole_window = match class {
        Some(HandsClass::Commit(CommitKind::Outward | CommitKind::Destructive, _)) => true,
        Some(_) => false,
        None => true,
    };
    if cover_whole_window {
        hash_whole_window_parts(&mut h, witness);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Computes `hands-step-v3\0` witness state hash (excluding `snapshot_id` and frame rect;
/// includes whole-window inputs and selected rows by default).
pub fn witness_state_hash(
    bundle_id: &str,
    team_id: &str,
    _snapshot_id: Option<&str>,
    verb: &HandVerb,
    witness: &LiveElementWitness,
) -> String {
    witness_state_hash_for_class(bundle_id, team_id, verb, witness, None)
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
