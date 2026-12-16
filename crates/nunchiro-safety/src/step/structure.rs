//! Language-independent structural classification, payment evidence, and commit kinds.
//!
//! Pure `#![no_std]` + `alloc` module (zero I/O, zero `unsafe`).
use super::labels::{
    CANCEL_CJK, CANCEL_COMMITMENT_CJK, CANCEL_COMMITMENT_NOUNS, CANCEL_WORDS, LOCAL_COMMIT_CJK,
    LOCAL_COMMIT_WORDS, ascii_words, has_ascii_phrase, normalize_text,
};
use super::{HandsControlFacts, HandsVerbKind, url_query_acts};
use alloc::string::String;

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
        }
    }

    pub fn in_sheet_or_dialog(&self) -> bool {
        matches!(
            self.role,
            "AXSheet" | "AXDialog" | "AXSystemDialog" | "AXApplicationDialog"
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
    let norm = normalize_text(&joined);
    if norm.trim().is_empty() {
        return FieldPaymentKind::None;
    }
    let words = ascii_words(&norm);

    if CARD_NUM_SUBS.iter().any(|s| norm.contains(s))
        || has_ascii_phrase(&words, &["card", "number"])
        || has_ascii_phrase(&words, &["credit", "card"])
        || has_ascii_phrase(&words, &["debit", "card"])
    {
        return FieldPaymentKind::CardNumber;
    }
    if EXPIRY_SUBS.iter().any(|s| norm.contains(s))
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
    if BANK_SUBS.iter().any(|s| norm.contains(s))
        || has_ascii_phrase(&words, &["routing", "number"])
        || has_ascii_phrase(&words, &["bank", "account"])
    {
        return FieldPaymentKind::BankAccount;
    }
    if AMBIGUOUS_SEC_SUBS.iter().any(|s| norm.contains(s))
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
    let norm = normalize_text(text);
    const WALLET_CJK: &[&str] = &[
        "카카오페이",
        "네이버페이",
        "토스페이",
        "삼성페이",
        "애플페이",
        "アップルペイ",
        "微信支付",
        "支付宝",
    ];
    if WALLET_CJK.iter().any(|s| norm.contains(s)) {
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
    let norm = normalize_text(text);
    if CANCEL_CJK.iter().any(|tok| norm.contains(tok)) {
        return true;
    }
    let words = ascii_words(&norm);
    words.iter().any(|w| CANCEL_WORDS.contains(&w.as_str()))
}

pub(crate) fn has_cancel_commitment_noun(text: &str) -> bool {
    let norm = normalize_text(text);
    if CANCEL_COMMITMENT_CJK.iter().any(|tok| norm.contains(tok)) {
        return true;
    }
    let words = ascii_words(&norm);
    words
        .iter()
        .any(|w| CANCEL_COMMITMENT_NOUNS.contains(&w.as_str()))
}

/// Closed list of read-only AppKit menu item action selectors (`AXIdentifier`).
const SAFE_APPKIT_ACTIONS: &[&str] = &[
    "copy:",
    "selectAll:",
    "performFindPanelAction:",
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
pub(crate) fn is_safe_pay_exit(facts: &HandsControlFacts<'_>) -> bool {
    if facts.verb != HandsVerbKind::Press || facts.is_default_button {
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

/// Language-independent structural `Safe` rules (evaluated ONLY after all Pay and Commit word
/// checks have passed, and only when container read is `Complete`).
pub(crate) fn is_structural_safe(facts: &HandsControlFacts<'_>) -> bool {
    if facts.is_default_button {
        return false;
    }
    match facts.verb {
        HandsVerbKind::Scroll => true,
        HandsVerbKind::SetValue => {
            let has_newline = facts
                .value_text
                .is_some_and(|v| v.contains('\r') || v.contains('\n'));
            !has_newline && !super::is_button_like_role(facts.role)
        }
        HandsVerbKind::Menu => {
            SAFE_APPKIT_ACTIONS.contains(&facts.action_id)
                || facts.shortcut.is_some_and(is_safe_menu_shortcut)
        }
        HandsVerbKind::Press => is_structural_safe_press(facts),
        HandsVerbKind::Select => false,
    }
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
        && link.same_origin
        && !link.has_query
        && !url_query_acts(link.url)
    {
        return true;
    }
    false
}

/// Returns `true` for web submit/default buttons used in Payment Rule Step 7.
pub(crate) fn is_web_submit_button(facts: &HandsControlFacts<'_>) -> bool {
    if !facts.scope.in_web_content {
        return false;
    }
    if facts.is_default_button || facts.role == "AXDefaultButton" {
        return true;
    }
    let id = normalize_text(facts.identifier);
    id.contains("submit") || id.contains("checkout") || id.contains("confirm")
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
        let norm = normalize_text(text);
        if LOCAL_COMMIT_CJK.iter().any(|tok| norm.contains(tok)) {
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
