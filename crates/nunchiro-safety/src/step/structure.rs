//! Language-independent structural classification, payment evidence, and commit kinds.
//!
//! Pure `#![no_std]` + `alloc` module (zero I/O, zero `unsafe`).
use super::labels::{
    CANCEL_CJK, CANCEL_COMMITMENT_CJK, CANCEL_COMMITMENT_NOUNS, CANCEL_WORDS, LOCAL_COMMIT_CJK,
    LOCAL_COMMIT_WORDS, ascii_words, compact_cjk_spaces, contains_homoglyph_confusable_script,
    contains_not_followed_by, has_ascii_phrase, normalize_for_risk,
};
use super::{HandsControlFacts, HandsVerbKind, url_query_acts};
use alloc::{string::String, vec::Vec};

/// Tri-state completeness of a risk fact scan (missing field = `Unread`, never `Complete`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScopeRead {
    Complete,
    Partial,
    #[default]
    Unread,
}

impl ScopeRead {
    pub const fn is_complete(self) -> bool {
        matches!(self, Self::Complete)
    }

    pub const fn is_incomplete(self) -> bool {
        !self.is_complete()
    }
}

/// Structured payment-field and amount evidence collected by the helper and judged in Rust.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PaymentEvidence {
    pub card_number: bool,
    pub card_code: bool,
    pub card_expiry: bool,
    pub bank_account: bool,
    pub amount: bool,
    pub wallet_button: bool,
    pub luhn_value: bool,
}

impl PaymentEvidence {
    /// A payment form exists when a scope has a card-number field, a Luhn card value,
    /// a wallet pay button, a bank-account field paired with an amount, or at least two
    /// of `(card_number, card_expiry, card_code)`.
    ///
    /// Note: `"Security code"` / `"보안 코드"` alone (`card_code` only) is NOT a payment form
    /// because two-factor OTP inputs use the same label.
    pub const fn has_payment_form(self) -> bool {
        if self.card_number || self.luhn_value || self.wallet_button {
            return true;
        }
        if self.bank_account && self.amount {
            return true;
        }
        let card_parts =
            (self.card_number as u8) + (self.card_expiry as u8) + (self.card_code as u8);
        card_parts >= 2
    }

    /// Any payment field or wallet signal (even a single weak hint like expiry, code, or bank).
    pub const fn has_any_evidence(self) -> bool {
        self.card_number
            || self.card_code
            || self.card_expiry
            || self.bank_account
            || self.wallet_button
            || self.luhn_value
    }

    /// Merges another `PaymentEvidence` into `self`.
    pub const fn merge(self, other: Self) -> Self {
        Self {
            card_number: self.card_number || other.card_number,
            card_code: self.card_code || other.card_code,
            card_expiry: self.card_expiry || other.card_expiry,
            bank_account: self.bank_account || other.bank_account,
            amount: self.amount || other.amount,
            wallet_button: self.wallet_button || other.wallet_button,
            luhn_value: self.luhn_value || other.luhn_value,
        }
    }
}

/// Classification of one input field's payment-field metadata (computed purely in Rust).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldPaymentKind {
    None,
    CardNumber,
    CardExpiry,
    /// Unambiguous CVV / CVC / CSC / `cc-csc` card verification field.
    CardCvv,
    /// Ambiguous `"security code"` / `"보안 코드"` that could be 2FA OTP unless paired with card fields.
    AmbiguousSecurityCode,
    BankAccount,
}

/// Menu item keyboard shortcut facts from macOS Accessibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShortcutFacts<'a> {
    pub key: &'a str,
    /// `kAXMenuItemCmdModifiersAttribute` bitmask (`0` = Command only, `1` = Shift+Command).
    pub modifiers: u32,
}

/// Link origin and query facts for `AXLink` controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LinkFacts<'a> {
    pub same_origin: bool,
    pub has_query: bool,
    pub url: &'a str,
    pub is_fragment_only: bool,
    pub page_url: &'a str,
}

fn luhn_check(digits: &[u8]) -> bool {
    if !(13..=19).contains(&digits.len()) {
        return false;
    }
    let mut sum = 0u32;
    for (i, &d) in digits.iter().rev().enumerate() {
        let mut n = u32::from(d);
        if i % 2 == 1 {
            n *= 2;
            if n > 9 {
                n -= 9;
            }
        }
        sum += n;
    }
    sum.is_multiple_of(10)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LuhnSep {
    Space,
    Dash,
}

fn luhn_sep(ch: char) -> Option<LuhnSep> {
    match ch {
        ' ' | '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => {
            Some(LuhnSep::Space)
        }
        '-' | '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{FE63}' | '\u{FF0D}' => Some(LuhnSep::Dash),
        _ => None,
    }
}

/// Returns `true` when `text` contains a Luhn-valid 13-19 digit payment card number aligned to
/// digit-group boundaries with consistent separator kind and non-zero leading digit (so two
/// adjacent phone numbers like `010-1234-5678 010-9876-5432` do not falsely classify as `Pay`).
pub fn contains_luhn_card_number(text: &str) -> bool {
    let norm = normalize_for_risk(text);
    let trimmed = norm.trim();
    if !trimmed.is_empty() {
        let mut standalone = Vec::new();
        let mut only_card_chars = true;
        for c in trimmed.chars() {
            if c.is_ascii_digit() {
                standalone.push(c as u8 - b'0');
            } else if luhn_sep(c).is_none() {
                only_card_chars = false;
                break;
            }
        }
        if only_card_chars
            && standalone.first().copied().unwrap_or(0) != 0
            && luhn_check(&standalone)
        {
            return true;
        }
    }
    let chars: Vec<char> = norm.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let mut groups: Vec<Vec<u8>> = Vec::new();
            let mut seps: Vec<LuhnSep> = Vec::new();
            let mut j = i;
            while j < chars.len() {
                let mut grp = Vec::new();
                while j < chars.len() && chars[j].is_ascii_digit() {
                    grp.push(chars[j] as u8 - b'0');
                    j += 1;
                }
                if !grp.is_empty() {
                    groups.push(grp);
                }
                if let Some(sep) = chars.get(j).copied().and_then(luhn_sep)
                    && chars.get(j + 1).is_some_and(char::is_ascii_digit)
                {
                    seps.push(sep);
                    j += 1;
                } else {
                    break;
                }
            }
            for start in 0..groups.len() {
                if groups[start].first().copied().unwrap_or(0) == 0 {
                    continue;
                }
                let mut acc: Vec<u8> = Vec::new();
                let mut req_sep: Option<LuhnSep> = None;
                for end in start..groups.len() {
                    if end > start {
                        let sep = seps[end - 1];
                        if let Some(req) = req_sep
                            && req != sep
                        {
                            break;
                        }
                        req_sep = Some(sep);
                    }
                    acc.extend_from_slice(&groups[end]);
                    if acc.len() > 19 {
                        break;
                    }
                    if acc.len() >= 13 && luhn_check(&acc) {
                        return true;
                    }
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

/// Enclosing container and rest-of-window facts from the helper's two-pass scan.
///
/// Defaults to `ScopeRead::Unread` on both passes so omitted facts always fail closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HandsScope<'a> {
    pub role: &'a str,
    pub subrole: &'a str,
    pub title: &'a str,
    pub read: ScopeRead,
    pub payment: PaymentEvidence,
    pub rest_payment: PaymentEvidence,
    pub rest_read: ScopeRead,
    pub edited: bool,
    pub in_web_content: bool,
    pub has_outward_default: bool,
    pub has_destructive_default: bool,
    /// A password field is in the container or elsewhere in the window.
    pub secure_field: bool,
    /// The container, or something it is in, has an identifier of its own.
    pub container_identified: bool,
}

impl<'a> HandsScope<'a> {
    /// Clean, completely read non-payment scope (for tests and verified complete scans).
    pub const fn complete() -> Self {
        Self {
            role: "",
            subrole: "",
            title: "",
            read: ScopeRead::Complete,
            payment: PaymentEvidence {
                card_number: false,
                card_code: false,
                card_expiry: false,
                bank_account: false,
                amount: false,
                wallet_button: false,
                luhn_value: false,
            },
            rest_payment: PaymentEvidence {
                card_number: false,
                card_code: false,
                card_expiry: false,
                bank_account: false,
                amount: false,
                wallet_button: false,
                luhn_value: false,
            },
            rest_read: ScopeRead::Complete,
            edited: false,
            in_web_content: false,
            has_outward_default: false,
            has_destructive_default: false,
            secure_field: false,
            container_identified: false,
        }
    }

    pub fn in_sheet_or_dialog(&self) -> bool {
        matches!(
            self.role,
            "AXSheet" | "AXPopover" | "AXDialog" | "AXSystemDialog" | "AXApplicationDialog"
        ) || matches!(
            self.subrole,
            "AXDialog" | "AXSystemDialog" | "AXApplicationDialog" | "AXApplicationAlertDialog"
        )
    }
}

/// Semantic severity of a Commit action (drives step hashing and future autonomy profiles).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitKind {
    Outward,
    Destructive,
    Local,
    Unknown,
}

/// Human-facing reason why an action requires an owner Step card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskReason {
    Outward,
    Destructive,
    Local,
    UnknownControl,
    PartialRead,
    WeakPayWord,
}

/// Pure risk classification for a Mac-app AX verb before execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandsClass {
    /// Non-commit interactive action permitted under an active per-app lease.
    Safe,
    /// State-mutating, outward, destructive, or unread commit requiring a witnessed Step card.
    Commit(CommitKind, AskReason),
    /// Payment-capable control: ALWAYS Tier 1 Handoff (never a Yes button anywhere).
    Pay,
}

impl HandsClass {
    pub const fn is_pay(self) -> bool {
        matches!(self, Self::Pay)
    }

    pub const fn is_safe(self) -> bool {
        matches!(self, Self::Safe)
    }

    pub const fn commit_kind(self) -> Option<CommitKind> {
        match self {
            Self::Commit(kind, _) => Some(kind),
            _ => None,
        }
    }
}

const CARD_NUM_SUBS: &[&str] = &[
    "cc-number",
    "cc_number",
    "cardnumber",
    "card_number",
    "card-number",
    "카드번호",
    "카드 번호",
    "カード番号",
    "卡号",
    "卡號",
    "kartennummer",
    "numero de carte",
    "numero de tarjeta",
    "numero do cartao",
];

const EXPIRY_SUBS: &[&str] = &[
    "cc-exp",
    "cc_exp",
    "exp-date",
    "exp_date",
    "mm/yy",
    "mm / yy",
    "mm/yyyy",
    "유효기간",
    "유효 기간",
    "有効期限",
    "有效期",
];

const CVV_SUBS: &[&str] = &["cc-csc", "cc_csc", "cvv", "cvc"];

const BANK_SUBS: &[&str] = &[
    "iban",
    "routing_number",
    "routing-number",
    "bank_account",
    "bank-account",
    "계좌번호",
    "계좌 번호",
    "口座番号",
    "银行账号",
    "銀行帳號",
    "kontonummer",
];

const AMBIGUOUS_SEC_SUBS: &[&str] = &[
    "securitycode",
    "security_code",
    "security-code",
    "보안 코드",
    "보안코드",
    "セキュリティコード",
    "安全码",
    "安全碼",
    "sicherheitscode",
    "code de securite",
    "codigo de seguridad",
];

/// Classifies one editable/secure field's metadata into a `FieldPaymentKind`.
pub fn classify_field_hint(
    label: &str,
    id: &str,
    placeholder: &str,
    luhn: bool,
) -> FieldPaymentKind {
    if luhn {
        return FieldPaymentKind::CardNumber;
    }
    let mut joined = String::with_capacity(label.len() + id.len() + placeholder.len() + 2);
    joined.push_str(label);
    joined.push(' ');
    joined.push_str(id);
    joined.push(' ');
    joined.push_str(placeholder);
    let norm = normalize_for_risk(&joined);
    if norm.trim().is_empty() {
        return FieldPaymentKind::None;
    }
    let cjk = compact_cjk_spaces(&norm);
    let words = ascii_words(&norm);

    if CARD_NUM_SUBS
        .iter()
        .any(|s| norm.contains(s) || cjk.contains(s))
        || has_ascii_phrase(&words, &["card", "number"])
        || has_ascii_phrase(&words, &["credit", "card"])
        || has_ascii_phrase(&words, &["debit", "card"])
    {
        return FieldPaymentKind::CardNumber;
    }
    if EXPIRY_SUBS
        .iter()
        .any(|s| norm.contains(s) || cjk.contains(s))
        || words
            .iter()
            .any(|w| matches!(w.as_str(), "expiry" | "expiration"))
        || has_ascii_phrase(&words, &["valid", "thru"])
        || has_ascii_phrase(&words, &["exp", "date"])
    {
        return FieldPaymentKind::CardExpiry;
    }
    if CVV_SUBS.iter().any(|s| norm.contains(s))
        || words
            .iter()
            .any(|w| matches!(w.as_str(), "cvv" | "cvc" | "csc"))
    {
        return FieldPaymentKind::CardCvv;
    }
    if BANK_SUBS
        .iter()
        .any(|s| norm.contains(s) || cjk.contains(s))
        || has_ascii_phrase(&words, &["routing", "number"])
        || has_ascii_phrase(&words, &["bank", "account"])
    {
        return FieldPaymentKind::BankAccount;
    }
    if AMBIGUOUS_SEC_SUBS
        .iter()
        .any(|s| norm.contains(s) || cjk.contains(s))
        || has_ascii_phrase(&words, &["security", "code"])
    {
        return FieldPaymentKind::AmbiguousSecurityCode;
    }

    FieldPaymentKind::None
}

/// Applies one field's payment classification into a `PaymentEvidence` accumulator.
pub fn record_field_hint(
    ev: &mut PaymentEvidence,
    label: &str,
    id: &str,
    placeholder: &str,
    luhn: bool,
) {
    if luhn {
        ev.luhn_value = true;
    }
    match classify_field_hint(label, id, placeholder, luhn) {
        FieldPaymentKind::None => {}
        FieldPaymentKind::CardNumber => ev.card_number = true,
        FieldPaymentKind::CardExpiry => ev.card_expiry = true,
        FieldPaymentKind::CardCvv | FieldPaymentKind::AmbiguousSecurityCode => ev.card_code = true,
        FieldPaymentKind::BankAccount => ev.bank_account = true,
    }
}

/// Detects wallet payment buttons (Apple Pay, Google Pay, PayPal, Shop Pay, KakaoPay, NaverPay, TossPay).
pub fn is_wallet_button_text(text: &str) -> bool {
    let norm = normalize_for_risk(text);
    let cjk = compact_cjk_spaces(&norm);
    const WALLET_CJK: &[&str] = &[
        "카카오페이",
        "카카오 페이",
        "네이버페이",
        "네이버 페이",
        "토스페이",
        "토스 페이",
        "삼성페이",
        "삼성 페이",
        "애플페이",
        "애플 페이",
        "アップルペイ",
        "アップル ペイ",
        "微信支付",
        "支付宝",
    ];
    // "페이지" is a page ("네이버 페이지"), and "페이" before 지갑, 지불 or 지급 is still the wallet.
    if WALLET_CJK.iter().any(|tok| {
        contains_not_followed_by(&cjk, tok, &['지'])
            || cjk.match_indices(tok).any(|(at, _)| {
                ["지갑", "지불", "지급"]
                    .iter()
                    .any(|pay| cjk[at + tok.len()..].starts_with(pay))
            })
    }) {
        return true;
    }
    let words = ascii_words(&norm);
    has_ascii_phrase(&words, &["apple", "pay"])
        || has_ascii_phrase(&words, &["google", "pay"])
        || has_ascii_phrase(&words, &["samsung", "pay"])
        || has_ascii_phrase(&words, &["shop", "pay"])
        || words
            .iter()
            .any(|w| matches!(w.as_str(), "paypal" | "kakaopay" | "naverpay" | "tosspay"))
}

pub(crate) fn has_cancel_word(text: &str) -> bool {
    let norm = normalize_for_risk(text);
    let cjk = compact_cjk_spaces(&norm);
    if CANCEL_CJK.iter().any(|tok| cjk.contains(tok)) {
        return true;
    }
    let words = ascii_words(&norm);
    words.iter().any(|w| CANCEL_WORDS.contains(&w.as_str()))
}

pub(crate) fn has_cancel_commitment_noun(text: &str) -> bool {
    let norm = normalize_for_risk(text);
    let cjk = compact_cjk_spaces(&norm);
    if CANCEL_COMMITMENT_CJK.iter().any(|tok| cjk.contains(tok)) {
        return true;
    }
    let words = ascii_words(&norm);
    words
        .iter()
        .any(|w| CANCEL_COMMITMENT_NOUNS.contains(&w.as_str()))
}

/// Closed list of read-only AppKit menu item action selectors (`AXIdentifier`).
/// Excludes `performFindPanelAction:` because it also dispatches Replace All.
const SAFE_APPKIT_ACTIONS: &[&str] = &[
    "copy:",
    "selectAll:",
    "centerSelectionInVisibleArea:",
    "zoomIn:",
    "zoomOut:",
    "resetZoom:",
    "actualSize:",
    "performZoom:",
    "performMiniaturize:",
    "toggleFullScreen:",
    "toggleSidebar:",
    "toggleToolbarShown:",
    "orderFrontStandardAboutPanel:",
    "showHelp:",
    "hide:",
    "unhideAllApplications:",
];

/// Closed list of local-commit AppKit menu item action selectors.
const LOCAL_APPKIT_ACTIONS: &[&str] = &[
    "saveDocument:",
    "newDocument:",
    "undo:",
    "redo:",
    "performClose:",
];

pub(crate) fn is_safe_menu_shortcut(shortcut: ShortcutFacts<'_>) -> bool {
    let key = shortcut.key.trim();
    if key.len() != 1 {
        return false;
    }
    let upper = key.to_ascii_uppercase();
    // macOS AXMenuItemCmdModifiers: 0 = Command only, 1 = Shift+Command.
    matches!(
        (upper.as_str(), shortcut.modifiers),
        ("C" | "A" | "F" | "G" | "M" | "+" | "=" | "-" | "0", 0) | ("+", 1)
    )
}

pub(crate) fn is_local_menu_shortcut(shortcut: ShortcutFacts<'_>) -> bool {
    let key = shortcut.key.trim();
    if key.len() != 1 {
        return false;
    }
    let upper = key.to_ascii_uppercase();
    matches!((upper.as_str(), shortcut.modifiers), ("S" | "N" | "Z", 0))
}

/// Structural exit/navigation controls allowed to leave a payment screen without triggering `Pay`
/// (caller MUST have already verified no strong pay, weak pay, or outward/destructive commit word).
/// Web content (`in_web_content == true`) NEVER satisfies this because web ARIA roles are forgeable.
pub(crate) fn is_safe_pay_exit(facts: &HandsControlFacts<'_>) -> bool {
    if facts.scope.in_web_content || facts.verb != HandsVerbKind::Press || facts.is_default_button {
        return false;
    }
    if facts.is_cancel_button {
        return !has_cancel_commitment_noun(facts.scope.title)
            && !has_cancel_commitment_noun(facts.title)
            && !has_cancel_commitment_noun(facts.label)
            && !has_cancel_commitment_noun(facts.linked_label);
    }
    if (facts.is_close_button || facts.subrole == "AXCloseButton") && !facts.scope.edited {
        return true;
    }
    matches!(
        facts.subrole,
        "AXTabButton" | "AXMinimizeButton" | "AXZoomButton" | "AXFullScreenButton"
    ) || matches!(
        facts.role,
        "AXDisclosureTriangle" | "AXScrollBar" | "AXSplitter" | "AXTab"
    )
}

fn has_any_homoglyph_script(facts: &HandsControlFacts<'_>) -> bool {
    [
        facts.title,
        facts.label,
        facts.linked_label,
        facts.description,
    ]
    .into_iter()
    .chain(facts.option)
    .chain(facts.menu_path.iter().copied())
    .any(contains_homoglyph_confusable_script)
}

/// Returns `true` when `facts` is a non-newline `SetValue` targeting a plain editable text role
/// (never secure/password fields or non-text controls like checkboxes/switches).
pub(crate) fn is_plain_text_set_value(facts: &HandsControlFacts<'_>) -> bool {
    if facts.verb != HandsVerbKind::SetValue {
        return false;
    }
    let has_newline = facts
        .value_text
        .is_some_and(|v| v.contains('\r') || v.contains('\n'));
    let is_editable_text_role = matches!(
        facts.role,
        "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox"
    ) && !facts.subrole.eq_ignore_ascii_case("AXSecureTextField")
        && !facts.subrole.eq_ignore_ascii_case("AXPasswordField");
    !has_newline && is_editable_text_role
}

/// Language-independent structural `Safe` rules (evaluated ONLY after all Pay and Commit word
/// checks have passed, and only when container and rest reads are `Complete`).
pub(crate) fn is_structural_safe(facts: &HandsControlFacts<'_>) -> bool {
    if facts.is_default_button || has_any_homoglyph_script(facts) {
        return false;
    }
    match facts.verb {
        HandsVerbKind::Scroll => true,
        HandsVerbKind::SetValue => is_plain_text_set_value(facts),
        HandsVerbKind::Menu => {
            SAFE_APPKIT_ACTIONS.contains(&facts.action_id)
                || facts.shortcut.is_some_and(is_safe_menu_shortcut)
        }
        HandsVerbKind::Press => is_structural_safe_press(facts),
        HandsVerbKind::Select => false,
    }
}

fn strip_url_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

pub(crate) fn is_same_origin_no_query_link(link: LinkFacts<'_>) -> bool {
    if !link.same_origin || link.has_query || link.is_fragment_only || url_query_acts(link.url) {
        return false;
    }
    let trimmed = link.url.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.ends_with('#') {
        return false;
    }
    let is_http = trimmed
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"));
    if !is_http {
        return false;
    }
    if trimmed.contains('#') {
        let page = link.page_url.trim();
        if page.is_empty() {
            return false;
        }
        if strip_url_fragment(trimmed).eq_ignore_ascii_case(strip_url_fragment(page)) {
            return false;
        }
    }
    true
}

fn is_structural_safe_press(facts: &HandsControlFacts<'_>) -> bool {
    if matches!(
        facts.role,
        "AXDisclosureTriangle" | "AXScrollBar" | "AXSplitter" | "AXTab"
    ) {
        return true;
    }
    if matches!(facts.role, "AXIncrementor" | "AXSlider")
        && !facts.scope.payment.has_payment_form()
        && !facts.scope.rest_payment.has_payment_form()
    {
        return true;
    }
    if matches!(
        facts.subrole,
        "AXTabButton"
            | "AXSearchField"
            | "AXClearButton"
            | "AXSortButton"
            | "AXMinimizeButton"
            | "AXZoomButton"
            | "AXFullScreenButton"
            | "AXOutlineRow"
            | "AXTableRow"
    ) {
        return true;
    }
    if (facts.parent_subrole == "AXSearchField" || facts.parent_role == "AXSearchField")
        && facts.role == "AXButton"
    {
        return true;
    }
    if matches!(facts.role, "AXRow" | "AXCell" | "AXOutlineRow")
        && (matches!(facts.parent_role, "AXOutline" | "AXTable" | "AXList")
            || matches!(facts.scope.role, "AXOutline" | "AXTable" | "AXList"))
        && !facts.scope.in_sheet_or_dialog()
    {
        return true;
    }
    if (facts.is_close_button || facts.subrole == "AXCloseButton") && !facts.scope.edited {
        return true;
    }
    if facts.is_cancel_button
        && !has_cancel_commitment_noun(facts.scope.title)
        && !has_cancel_commitment_noun(facts.title)
        && !has_cancel_commitment_noun(facts.label)
        && !has_cancel_commitment_noun(facts.linked_label)
    {
        return true;
    }
    if facts.role == "AXLink"
        && let Some(link) = facts.link
        && is_same_origin_no_query_link(link)
    {
        return true;
    }
    false
}

const WEB_SUBMIT_WORDS: &[&str] = &[
    // EN (excludes pure send/acknowledge words: send, ok, done)
    "submit",
    "continue",
    "proceed",
    "confirm",
    "complete",
    "finish",
    "next",
    "place",
    "order",
    "book",
    "subscribe",
    "checkout",
    "agree",
    "accept",
    // DE
    "weiter",
    "fortfahren",
    "bestatigen",
    "abschliessen",
    "bestellen",
    "buchen",
    "zustimmen",
    // FR
    "continuer",
    "suivant",
    "valider",
    "confirmer",
    "soumettre",
    "terminer",
    "commander",
    "accepter",
    "poursuivre",
    // ES / PT
    "continuar",
    "siguiente",
    "avancar",
    "proximo",
    "confirmar",
    "finalizar",
    "completar",
    "concluir",
    "tramitar",
    "proceder",
    "prosseguir",
    "aceptar",
    "aceitar",
    "realizar",
    "pedir",
    // IT
    "continua",
    "avanti",
    "conferma",
    "completa",
    "procedi",
    "ordina",
];

const WEB_SUBMIT_CJK: &[&str] = &[
    // KO (excludes pure send/acknowledge words: 확인, 보내기)
    "제출",
    "계속",
    "다음",
    "진행",
    "완료",
    "주문",
    "예약",
    "구독",
    "동의",
    "수락",
    "등록",
    // JA (excludes pure send/acknowledge words: 送信, 確認)
    "続行",
    "次へ",
    "進む",
    "確定",
    "完了",
    "提出",
    "注文",
    "予約",
    "同意",
    "申し込む",
    "申込",
    // ZH (excludes pure send words: 发送, 發送)
    "提交",
    "继续",
    "繼續",
    "下一步",
    "确认",
    "確認",
    "完成",
    "下单",
    "下單",
    "同意",
    "确定",
    "確定",
];

/// Returns `true` for web submit/default buttons used in Payment Rule Step 7 (and Step 5).
pub(crate) fn is_web_submit_button(facts: &HandsControlFacts<'_>) -> bool {
    if !facts.scope.in_web_content {
        return false;
    }
    if facts.is_default_button || facts.role == "AXDefaultButton" {
        return true;
    }
    let id = normalize_for_risk(facts.identifier);
    if id.contains("submit")
        || id.contains("checkout")
        || id.contains("confirm")
        || id.contains("continue")
        || id.contains("proceed")
        || id.contains("order")
    {
        return true;
    }
    if !matches!(facts.verb, HandsVerbKind::Press | HandsVerbKind::Select) {
        return false;
    }
    for text in [
        facts.label,
        facts.title,
        facts.linked_label,
        facts.description,
    ] {
        let norm = normalize_for_risk(text);
        if norm.trim().is_empty() {
            continue;
        }
        let cjk = compact_cjk_spaces(&norm);
        if WEB_SUBMIT_CJK.iter().any(|tok| cjk.contains(tok)) {
            return true;
        }
        let words = ascii_words(&norm);
        if words.iter().any(|w| WEB_SUBMIT_WORDS.contains(&w.as_str())) {
            return true;
        }
    }
    false
}

/// Classifies a non-Safe, non-Outward, non-Destructive control as `CommitKind::Local` vs `Unknown`.
pub(crate) fn classify_local_or_unknown(facts: &HandsControlFacts<'_>) -> CommitKind {
    // A container with an outward or destructive default button raises checkboxes/switches in it.
    if matches!(facts.role, "AXCheckBox" | "AXRadioButton" | "AXSwitch") {
        if facts.scope.has_destructive_default {
            return CommitKind::Destructive;
        }
        if facts.scope.has_outward_default {
            return CommitKind::Outward;
        }
        return CommitKind::Local;
    }
    if (facts.is_close_button || facts.subrole == "AXCloseButton") && facts.scope.edited {
        return CommitKind::Local;
    }
    if facts.verb == HandsVerbKind::Menu
        && (LOCAL_APPKIT_ACTIONS.contains(&facts.action_id)
            || facts.shortcut.is_some_and(is_local_menu_shortcut))
    {
        return CommitKind::Local;
    }
    for text in [facts.label, facts.title, facts.linked_label] {
        let norm = normalize_for_risk(text);
        let cjk = compact_cjk_spaces(&norm);
        if LOCAL_COMMIT_CJK.iter().any(|tok| cjk.contains(tok)) {
            return CommitKind::Local;
        }
        let words = ascii_words(&norm);
        if words
            .iter()
            .any(|w| LOCAL_COMMIT_WORDS.contains(&w.as_str()))
        {
            return CommitKind::Local;
        }
    }
    CommitKind::Unknown
}
