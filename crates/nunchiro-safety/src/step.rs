//! Pure witnessed browser Step, Lease, and Pay decision classifier (ADR 0003).
//!
//! Zero filesystem, process, network, or JSON library dependencies: callers extract witness
//! evidence and compute the SHA-256 state hash outside the kernel and pass closed facts here.
pub mod labels;
pub mod structure;

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use labels::{
    CJK_STRONG_PAY, CJK_WEAK_PAY, DESTRUCTIVE_CJK, DESTRUCTIVE_PHRASES, DESTRUCTIVE_WORDS,
    GENERIC_COMMIT_CJK, GENERIC_COMMIT_WORDS, GERMAN_COMPOUND_PAY, NON_PAY_COLLOCATIONS,
    OUTWARD_CJK, OUTWARD_WORDS, STRONG_PAY_PHRASES, STRONG_PAY_WORDS, WEAK_PAY_WORDS, ascii_words,
    compact_cjk_spaces, contains_homoglyph_confusable_script, contains_not_followed_by,
    has_ascii_phrase, is_harmless_whole_label, is_safe_pay_exit_label, normalize_for_risk,
};
use nunchiro_vocab::HandsProfile;
pub use structure::{
    AskReason, CommitKind, FieldPaymentKind, HandsClass, HandsScope, LinkFacts, PaymentEvidence,
    ScopeRead, ShortcutFacts, classify_field_hint, contains_luhn_card_number,
    is_wallet_button_text, record_field_hint,
};
use structure::{
    classify_local_or_unknown, has_cancel_commitment_noun, has_cancel_word,
    is_plain_text_set_value, is_safe_pay_exit, is_structural_safe, is_web_submit_button,
};

/// Refusal prefix when a previously approved Step no longer matches the live page.
pub const STEP_STALE: &str = "step_stale";

/// Closed pure facts extracted from the live page witness and the owner's grant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepWitnessFacts<'a> {
    /// Non-`None` when another element covers the target control (label/tag of covering element).
    pub covered: Option<&'a str>,
    /// Target click coordinates read under the witness gate (`None` for a key press).
    pub point: Option<(f64, f64)>,
    /// Whether the live control commits an external or state-mutating action (send, post, delete...).
    pub commit: bool,
    /// Whether the live control can move money (never receives a Nunchiro yes).
    pub pay: bool,
    /// Precomputed hex SHA-256 of the witnessed page state words.
    pub state_hash: &'a str,
    /// State hash of the owner's explicit yes to this exact verb, if one was granted.
    pub owner_witness: Option<&'a str>,
}

/// Pure decision returned by `decide_step()`.
#[derive(Debug, Clone, PartialEq)]
pub enum StepDecision {
    /// Proceed with the press at `point` (`None` for a key press).
    Press(Option<(f64, f64)>),
    /// The owner must pay by hand; nothing is pressed regardless of any prior yes.
    Pay,
    /// Raise a Step card carrying the witnessed page state hash.
    Step(String),
    /// Refuse without pressing (covered control or stale/missing witness).
    Refuse(String),
}

fn stale_refusal(why: &str) -> StepDecision {
    StepDecision::Refuse(format!(
        "{STEP_STALE}: {why} since the owner's yes; nothing was pressed. Take a snapshot; pressing it again asks the owner again"
    ))
}

/// Pure witnessed Step classifier: decides whether to press, hand off for payment, raise a Step
/// card, or fail closed with a refusal.
pub fn decide_step(facts: &StepWitnessFacts<'_>) -> StepDecision {
    if let Some(covered) = facts.covered {
        let clean: String = covered
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        return StepDecision::Refuse(format!(
            "covered: the control is under {clean} now; nothing was pressed. Take a snapshot"
        ));
    }
    if !facts.commit {
        return match facts.owner_witness {
            Some(_) => stale_refusal("the control no longer commits"),
            None => StepDecision::Press(facts.point),
        };
    }
    if facts.pay {
        return StepDecision::Pay;
    }
    if facts.state_hash.is_empty() {
        return stale_refusal("the page state was unavailable");
    }
    match facts.owner_witness {
        Some(h) if h == facts.state_hash => StepDecision::Press(facts.point),
        Some(_) => stale_refusal("the page changed"),
        None => StepDecision::Step(facts.state_hash.to_string()),
    }
}

/// Whether a Lease for `lease` covers `host`: exact ASCII case-insensitive host match (ignoring
/// trailing dots), never a subdomain, and never empty.
pub fn host_matches_lease(host: &str, lease: Option<&str>) -> bool {
    let host = host.trim_end_matches('.');
    !host.is_empty() && lease.is_some_and(|l| l.trim_end_matches('.').eq_ignore_ascii_case(host))
}

/// Whether navigating to `url` counts as an acting verb because it carries a query string (`?`),
/// including query strings inside fragment routes (`#/confirm?id=1`): a GET can confirm an action.
pub fn url_query_acts(url: &str) -> bool {
    url.contains('?')
}

/// Closed Mac-app verb kind classified by `classify_hands_action()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HandsVerbKind {
    #[default]
    Press,
    SetValue,
    Select,
    Menu,
    Scroll,
}

/// Pure witness metadata extracted from a live Mac app element or menu item before execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HandsControlFacts<'a> {
    pub verb: HandsVerbKind,
    pub role: &'a str,
    pub subrole: &'a str,
    pub title: &'a str,
    pub label: &'a str,
    /// Linked label resolved from `AXTitleUIElement` or `AXLabelUIElements` only.
    pub linked_label: &'a str,
    pub description: &'a str,
    pub identifier: &'a str,
    /// AppKit menu item action selector (`AXIdentifier`, e.g., `copy:`, `saveDocument:`).
    pub action_id: &'a str,
    pub shortcut: Option<ShortcutFacts<'a>>,
    pub window_title: &'a str,
    pub is_default_button: bool,
    pub is_cancel_button: bool,
    pub is_close_button: bool,
    pub target_is_payment_field: bool,
    pub target_value_luhn: bool,
    pub parent_role: &'a str,
    pub parent_subrole: &'a str,
    pub link: Option<LinkFacts<'a>>,
    pub scope: HandsScope<'a>,
    /// Text being written by a `SetValue` verb (checked for newline submit bypass).
    pub value_text: Option<&'a str>,
    /// Selected option text for `Select` verbs (classified alongside the target control).
    pub option: Option<&'a str>,
    /// Menu bar path segments for `Menu` verbs.
    pub menu_path: &'a [&'a str],
}

fn is_currency_symbol(ch: char) -> bool {
    matches!(ch, '$' | '€' | '£' | '¥' | '₩' | '₹' | '¢')
}

fn is_cjk_multiplier(ch: char) -> bool {
    matches!(
        ch,
        '십' | '백'
            | '천'
            | '만'
            | '억'
            | '조'
            | '十'
            | '百'
            | '千'
            | '万'
            | '萬'
            | '亿'
            | '億'
            | '兆'
    )
}

/// Returns `true` when `text` contains a money amount such as `$49.99`, `19,99 €`, `₩40,000`,
/// `5만원`, `5万円`, `10万元`, `$\n  49.99`, `CHF 20.00`, `12 EUR`, or `49 zł`.
pub fn has_money_amount(text: &str) -> bool {
    const CODES: &[&str] = &[
        "usd", "eur", "gbp", "jpy", "krw", "cad", "aud", "chf", "cny", "inr", "pln", "sek", "nok",
        "dkk", "czk", "huf", "brl", "mxn", "hkd", "sgd", "nzd", "zar",
    ];
    let norm = normalize_for_risk(text);
    let chars: Vec<char> = norm.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if is_currency_symbol(ch) {
            let mut k = i + 1;
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            let digit_after = chars.get(k).is_some_and(char::is_ascii_digit);
            let mut p = i;
            while p > 0 && chars[p - 1].is_whitespace() {
                p -= 1;
            }
            let digit_before = p > 0 && chars[p - 1].is_ascii_digit();
            if digit_after || digit_before {
                return true;
            }
        }
        if matches!(ch, '원' | '円' | '元') {
            let mut p = i;
            while p > 0 && (chars[p - 1].is_whitespace() || is_cjk_multiplier(chars[p - 1])) {
                p -= 1;
            }
            if p > 0 && chars[p - 1].is_ascii_digit() {
                return true;
            }
        }
    }
    if text.to_lowercase().contains("zł") && norm.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    let words = ascii_words(&norm);
    for pair in words.windows(2) {
        let (a, b) = (pair[0].as_str(), pair[1].as_str());
        let a_digit = a.chars().any(|c| c.is_ascii_digit());
        let b_digit = b.chars().any(|c| c.is_ascii_digit());
        if ((CODES.contains(&a) || a == "zl") && b_digit)
            || (a_digit && (CODES.contains(&b) || b == "zl"))
        {
            return true;
        }
    }
    false
}

/// Returns `true` when `text` contains a strong, unambiguous payment signal or money amount.
pub fn has_strong_pay_signal(text: &str) -> bool {
    let norm = normalize_for_risk(text);
    if norm.trim().is_empty() {
        return false;
    }
    if has_money_amount(text) || is_wallet_button_text(text) {
        return true;
    }
    let cjk = compact_cjk_spaces(&norm);
    if CJK_STRONG_PAY.iter().any(|tok| cjk.contains(tok)) {
        return true;
    }
    // Subscribe CJK terms excluding "subscriber" (`購読者`, `订阅者`, `訂閱者`).
    if contains_not_followed_by(&cjk, "購読", &['者'])
        || contains_not_followed_by(&cjk, "订阅", &['者'])
        || contains_not_followed_by(&cjk, "訂閱", &['者'])
    {
        return true;
    }
    if GERMAN_COMPOUND_PAY.iter().any(|tok| norm.contains(tok)) {
        return true;
    }
    let words = ascii_words(&norm);
    if STRONG_PAY_PHRASES
        .iter()
        .any(|phrase| has_ascii_phrase(&words, phrase))
    {
        return true;
    }
    words.iter().any(|w| STRONG_PAY_WORDS.contains(&w.as_str()))
}

fn strip_non_pay_collocations(words: &[String]) -> Vec<&str> {
    let mut skip = alloc::vec![false; words.len()];
    for phrase in NON_PAY_COLLOCATIONS {
        if words.len() < phrase.len() {
            continue;
        }
        for i in 0..=words.len() - phrase.len() {
            if words[i..i + phrase.len()]
                .iter()
                .zip(phrase.iter())
                .all(|(a, b)| a == b)
            {
                for flag in &mut skip[i..i + phrase.len()] {
                    *flag = true;
                }
            }
        }
    }
    words
        .iter()
        .enumerate()
        .filter_map(|(i, w)| (!skip[i]).then_some(w.as_str()))
        .collect()
}

/// Returns `true` when `text` contains a weak payment word (`order`, `book`, `charge`, `transfer`,
/// `subscribe`, `total`, `주문`, `예약`, `注文`, etc.) excluding known benign collocations like
/// `"sort order"`, `"address book"`, and `"구독자"`.
pub fn has_weak_pay_signal(text: &str) -> bool {
    let norm = normalize_for_risk(text);
    if norm.trim().is_empty() {
        return false;
    }
    let cjk = compact_cjk_spaces(&norm);
    if CJK_WEAK_PAY.iter().any(|tok| cjk.contains(tok)) {
        return true;
    }
    // Korean bare `구독` is weak pay, EXCEPT `구독자` ("subscriber").
    if contains_not_followed_by(&cjk, "구독", &['자']) {
        return true;
    }
    let words = ascii_words(&norm);
    let filtered = strip_non_pay_collocations(&words);
    filtered.iter().any(|w| WEAK_PAY_WORDS.contains(w))
}

/// Returns `true` when `text` signals a strong payment or purchase action (multi-language + currency).
pub fn has_pay_signal(text: &str) -> bool {
    has_strong_pay_signal(text)
}

/// Returns `true` when `text` matches a payment field hint (unambiguous card/bank field, or
/// `"security code"` / `"보안 코드"` for display-field filtering).
pub fn has_payment_field_hint(text: &str) -> bool {
    !matches!(
        classify_field_hint(text, "", "", false),
        FieldPaymentKind::None
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextCommitLevel {
    None,
    Generic,
    Cancel,
    Outward,
    Destructive,
}

impl TextCommitLevel {
    fn max(self, other: Self) -> Self {
        let rank = |l: Self| match l {
            Self::None => 0,
            Self::Generic => 1,
            Self::Cancel => 2,
            Self::Outward => 3,
            Self::Destructive => 4,
        };
        if rank(other) > rank(self) {
            other
        } else {
            self
        }
    }
}

fn classify_text_commit(text: &str) -> TextCommitLevel {
    let norm = normalize_for_risk(text);
    if norm.trim().is_empty() {
        return TextCommitLevel::None;
    }
    let cjk = compact_cjk_spaces(&norm);
    let words = ascii_words(&norm);
    if DESTRUCTIVE_CJK.iter().any(|tok| cjk.contains(tok))
        || DESTRUCTIVE_PHRASES
            .iter()
            .any(|p| has_ascii_phrase(&words, p))
        || words
            .iter()
            .any(|w| DESTRUCTIVE_WORDS.contains(&w.as_str()))
    {
        return TextCommitLevel::Destructive;
    }
    if OUTWARD_CJK.iter().any(|tok| cjk.contains(tok))
        || words.iter().any(|w| OUTWARD_WORDS.contains(&w.as_str()))
    {
        return TextCommitLevel::Outward;
    }
    if has_cancel_word(text) {
        return TextCommitLevel::Cancel;
    }
    if GENERIC_COMMIT_CJK.iter().any(|tok| cjk.contains(tok))
        || has_ascii_phrase(&words, &["do", "not"])
        || has_ascii_phrase(&words, &["don", "t"])
        || words
            .iter()
            .any(|w| GENERIC_COMMIT_WORDS.contains(&w.as_str()))
    {
        return TextCommitLevel::Generic;
    }
    TextCommitLevel::None
}

/// Returns `true` when `text` signals a state-mutating, outward, or destructive commit action.
pub fn has_commit_signal(text: &str) -> bool {
    classify_text_commit(text) != TextCommitLevel::None
}

pub(crate) fn is_button_like_role(role: &str) -> bool {
    matches!(
        role,
        "" | "AXButton"
            | "AXMenuButton"
            | "AXPopUpButton"
            | "AXMenuItem"
            | "AXLink"
            | "AXDefaultButton"
    )
}

fn target_texts<'a>(facts: &'a HandsControlFacts<'a>) -> impl Iterator<Item = &'a str> {
    [
        facts.title,
        facts.label,
        facts.linked_label,
        facts.description,
        facts.identifier,
    ]
    .into_iter()
    .chain(facts.option)
    .chain(facts.menu_path.iter().copied())
}

fn human_facing_labels<'a>(facts: &'a HandsControlFacts<'a>) -> [&'a str; 4] {
    [
        facts.label,
        facts.title,
        facts.linked_label,
        facts.description,
    ]
}

fn target_is_payment_field(facts: &HandsControlFacts<'_>) -> bool {
    if facts.target_is_payment_field || facts.target_value_luhn {
        return true;
    }
    if facts.verb == HandsVerbKind::SetValue
        && facts.value_text.is_some_and(contains_luhn_card_number)
    {
        return true;
    }
    if facts.verb == HandsVerbKind::Select && facts.option.is_some_and(contains_luhn_card_number) {
        return true;
    }
    let combined = facts.scope.payment.merge(facts.scope.rest_payment);
    let has_other_pay_field = combined.card_number
        || combined.card_expiry
        || combined.bank_account
        || combined.wallet_button
        || combined.luhn_value;
    for lbl in human_facing_labels(facts) {
        let kind = classify_field_hint(lbl, facts.identifier, facts.description, false);
        match kind {
            FieldPaymentKind::None => {}
            FieldPaymentKind::CardNumber
            | FieldPaymentKind::CardExpiry
            | FieldPaymentKind::CardCvv
            | FieldPaymentKind::BankAccount => return true,
            FieldPaymentKind::AmbiguousSecurityCode => {
                // Scoped "security code" rule: only payment when paired with another payment field.
                if has_other_pay_field {
                    return true;
                }
            }
        }
    }
    false
}

fn target_commit_level(facts: &HandsControlFacts<'_>) -> TextCommitLevel {
    let mut level = TextCommitLevel::None;
    for text in target_texts(facts) {
        level = level.max(classify_text_commit(text));
    }
    if level == TextCommitLevel::Cancel {
        let has_commitment_noun = has_cancel_commitment_noun(facts.scope.title)
            || target_texts(facts).any(has_cancel_commitment_noun);
        if has_commitment_noun {
            return TextCommitLevel::Outward;
        }
        if facts.is_cancel_button {
            return TextCommitLevel::None;
        }
    }
    level
}

fn matches_closed_harmless_table(facts: &HandsControlFacts<'_>) -> bool {
    if facts.scope.in_sheet_or_dialog() {
        return false;
    }
    match facts.verb {
        HandsVerbKind::Menu => {
            let segments: &[&str] = if facts.menu_path.len() >= 2 {
                &facts.menu_path[1..]
            } else if !facts.menu_path.is_empty() {
                facts.menu_path
            } else {
                core::slice::from_ref(&facts.label)
            };
            if segments.is_empty() || !segments.iter().all(|seg| is_harmless_whole_label(seg)) {
                return false;
            }
            human_facing_labels(facts)
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .all(is_harmless_whole_label)
        }
        HandsVerbKind::Press => {
            if matches!(facts.role, "AXCheckBox" | "AXRadioButton" | "AXSwitch") {
                return false;
            }
            if facts.scope.edited && (facts.is_close_button || facts.subrole == "AXCloseButton") {
                return false;
            }
            // Require EVERY non-empty human-facing label on the control to pass the closed table
            // so `title="More"` cannot shadow `description="Apply"`.
            let mut any_non_empty = false;
            for lbl in human_facing_labels(facts) {
                if lbl.trim().is_empty() {
                    continue;
                }
                any_non_empty = true;
                if facts.scope.edited && is_safe_pay_exit_label(lbl) {
                    return false;
                }
                if !is_harmless_whole_label(lbl) {
                    return false;
                }
            }
            any_non_empty
        }
        HandsVerbKind::Select => {
            if human_facing_labels(facts)
                .into_iter()
                .any(contains_homoglyph_confusable_script)
            {
                return false;
            }
            facts
                .option
                .is_some_and(|opt| is_harmless_whole_label(opt.trim()))
        }
        HandsVerbKind::SetValue | HandsVerbKind::Scroll => false,
    }
}

fn is_safe_exit_on_payment_screen(facts: &HandsControlFacts<'_>, commit: TextCommitLevel) -> bool {
    if facts.scope.in_web_content || commit != TextCommitLevel::None || facts.is_default_button {
        return false;
    }
    is_safe_pay_exit(facts)
}

/// Evaluates the 8-step Payment rule before Commit/Safe classification.
fn check_payment_rules(
    facts: &HandsControlFacts<'_>,
    commit: TextCommitLevel,
) -> Option<HandsClass> {
    // 1. Strong pay phrase or money amount on target control.
    if target_texts(facts).any(has_strong_pay_signal) {
        return Some(HandsClass::Pay);
    }
    if facts.verb == HandsVerbKind::SetValue
        && (facts.is_default_button
            || is_button_like_role(facts.role)
            || commit != TextCommitLevel::None)
        && facts.value_text.is_some_and(has_strong_pay_signal)
    {
        return Some(HandsClass::Pay);
    }

    // 2. Target is a payment field (scoped security-code rule) or its value/option passes Luhn.
    if target_is_payment_field(facts) {
        return Some(HandsClass::Pay);
    }

    let safe_exit = is_safe_exit_on_payment_screen(facts, commit);

    // 3. Payment form in the container.
    if facts.scope.payment.has_payment_form()
        && (facts.verb == HandsVerbKind::SetValue || !safe_exit)
    {
        return Some(HandsClass::Pay);
    }

    // 4. Payment form in the rest of the window (e.g., nested iframe card form).
    // Never exempt web content, AXLink, or web submit buttons when a payment form exists in rest.
    if facts.scope.rest_payment.has_payment_form() && !safe_exit {
        let is_known_safe = !facts.scope.in_web_content
            && facts.role != "AXLink"
            && !is_web_submit_button(facts)
            && commit == TextCommitLevel::None
            && (is_structural_safe(facts) || matches_closed_harmless_table(facts));
        if facts.is_default_button
            || commit != TextCommitLevel::None
            || matches!(
                facts.verb,
                HandsVerbKind::Menu | HandsVerbKind::Select | HandsVerbKind::SetValue
            )
            || !is_known_safe
        {
            return Some(HandsClass::Pay);
        }
    }

    // 5. Weak pay word + payment evidence / amount / incomplete container / incomplete web rest -> Pay.
    let has_weak_pay = target_texts(facts).any(has_weak_pay_signal);
    if has_weak_pay {
        let elevated = facts.scope.payment.amount
            || facts.scope.payment.has_any_evidence()
            || facts.scope.rest_payment.has_any_evidence()
            || facts.scope.read.is_incomplete()
            || (facts.scope.rest_read.is_incomplete() && facts.scope.in_web_content);
        if elevated {
            return Some(HandsClass::Pay);
        }
    }

    // 7. Container or rest is Partial/Unread + target is commit/unknown + (amount or web submit).
    // Evaluated BEFORE Step 6's Commit(WeakPayWord) return to preserve monotonicity.
    // Non-payment plain text-role SetValue (e.g. typing into a search box on a partial-read page
    // with a price) falls through to Commit(PartialRead) instead of Pay; payment-field/Luhn/newline
    // SetValue is already caught by Rules 1-3 or excluded by `is_plain_text_set_value`.
    let any_incomplete = facts.scope.read.is_incomplete() || facts.scope.rest_read.is_incomplete();
    let plain_text_edit = is_plain_text_set_value(facts)
        && commit == TextCommitLevel::None
        && !facts.is_default_button
        && !has_weak_pay;
    if any_incomplete && !safe_exit && !plain_text_edit {
        let is_known_nav = !facts.scope.in_web_content
            && facts.role != "AXLink"
            && !is_web_submit_button(facts)
            && commit == TextCommitLevel::None
            && !facts.is_default_button
            && (is_structural_safe(facts) || matches_closed_harmless_table(facts));
        let is_commit_or_unknown = commit != TextCommitLevel::None || !is_known_nav;
        if is_commit_or_unknown && (facts.scope.payment.amount || is_web_submit_button(facts)) {
            return Some(HandsClass::Pay);
        }
    }

    // 6. Weak pay word alone (when not escalated to Pay by Step 5 or Step 7).
    // Preserve Destructive/Outward commit severity when paired with a weak pay word (e.g. "구독 해지").
    if has_weak_pay {
        let kind = match commit {
            TextCommitLevel::Destructive => CommitKind::Destructive,
            TextCommitLevel::Outward => CommitKind::Outward,
            _ => CommitKind::Unknown,
        };
        return Some(HandsClass::Commit(kind, AskReason::WeakPayWord));
    }

    None
}

/// Classifies a Mac-app Hands verb using the canonical Payment, Commit, and Structural Safe rules.
pub fn classify_hands_action(facts: &HandsControlFacts<'_>) -> HandsClass {
    if facts.verb == HandsVerbKind::Scroll {
        return HandsClass::Safe;
    }

    let commit = target_commit_level(facts);

    // Steps 1-7: Payment rules (including WeakPayWord).
    if let Some(pay_or_weak) = check_payment_rules(facts, commit) {
        return pay_or_weak;
    }

    // Outward / Destructive / Generic Commit words ALWAYS override structural roles (Trojan guard).
    match commit {
        TextCommitLevel::Destructive => {
            return HandsClass::Commit(CommitKind::Destructive, AskReason::Destructive);
        }
        TextCommitLevel::Outward => {
            return HandsClass::Commit(CommitKind::Outward, AskReason::Outward);
        }
        TextCommitLevel::Cancel | TextCommitLevel::Generic => {
            let reason =
                if facts.scope.read.is_incomplete() || facts.scope.rest_read.is_incomplete() {
                    AskReason::PartialRead
                } else {
                    AskReason::UnknownControl
                };
            return HandsClass::Commit(CommitKind::Unknown, reason);
        }
        TextCommitLevel::None => {}
    }

    // Step 8 / missing-fact guard: incomplete container OR incomplete rest is NEVER Safe.
    if facts.scope.read.is_incomplete() || facts.scope.rest_read.is_incomplete() {
        let kind = classify_local_or_unknown(facts);
        return HandsClass::Commit(kind, AskReason::PartialRead);
    }

    // Default buttons fail closed to Commit.
    if facts.is_default_button {
        return HandsClass::Commit(CommitKind::Unknown, AskReason::UnknownControl);
    }

    // Language-independent structural Safe rules.
    if is_structural_safe(facts) {
        return HandsClass::Safe;
    }

    // Closed whole-label harmless view/navigation table.
    if matches_closed_harmless_table(facts) {
        return HandsClass::Safe;
    }

    // Remaining controls fail closed to Local or Unknown Commit.
    let kind = classify_local_or_unknown(facts);
    let reason = match kind {
        CommitKind::Destructive => AskReason::Destructive,
        CommitKind::Outward => AskReason::Outward,
        CommitKind::Local => AskReason::Local,
        CommitKind::Unknown => {
            if facts.scope.rest_read.is_incomplete() {
                AskReason::PartialRead
            } else {
                AskReason::UnknownControl
            }
        }
    };
    HandsClass::Commit(kind, reason)
}

/// Evaluates a Mac-app Hands verb through the canonical `decide_step()` state machine.
pub fn decide_hands_step(
    facts: &HandsControlFacts<'_>,
    state_hash: &str,
    owner_witness: Option<&str>,
) -> StepDecision {
    let (commit, pay) = match classify_hands_action(facts) {
        HandsClass::Safe => (false, false),
        HandsClass::Commit(_, _) => (true, false),
        HandsClass::Pay => (true, true),
    };
    decide_step(&StepWitnessFacts {
        covered: None,
        point: None,
        commit,
        pay,
        state_hash,
        owner_witness,
    })
}

// Per-app autonomy profiles: how long and how much a lease covers, and which classified action runs without a card. A
// profile only ever removes the question for a `Local` change: `Pay`, `Outward`, `Destructive` and what was not read to
// the end ask in every profile.

/// What one lease covers. `lease_ms` is `None` when it lasts until the chat ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandsBudget {
    pub lease_ms: Option<u64>,
    pub ops: u32,
    pub idle_ms: u64,
}

const MINUTE: u64 = 60 * 1000;

pub const fn hands_budget(profile: HandsProfile) -> HandsBudget {
    match profile {
        HandsProfile::Careful => HandsBudget {
            lease_ms: Some(60 * MINUTE),
            ops: 150,
            idle_ms: 10 * MINUTE,
        },
        HandsProfile::Smooth => HandsBudget {
            lease_ms: Some(120 * MINUTE),
            ops: 300,
            idle_ms: 15 * MINUTE,
        },
        HandsProfile::TrustedApp => HandsBudget {
            lease_ms: None,
            ops: 500,
            idle_ms: 30 * MINUTE,
        },
    }
}

/// What caps the owner's stored profile right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AutonomyFacts {
    pub stored: HandsProfile,
    /// A web browser, an app allowed as one, or an Electron app: a web page can draw any button.
    pub web_app: bool,
    /// The control itself is in web content.
    pub web_target: bool,
    /// The lease started without a card.
    pub auto_lease: bool,
    /// The chat read the web or mail: its words may steer the chat. What Hands itself read does not count.
    pub outside_web: bool,
    /// The circuit breaker fired.
    pub tripped: bool,
}

impl AutonomyFacts {
    pub fn effective(self) -> HandsProfile {
        if self.tripped {
            return HandsProfile::Careful;
        }
        let capped = self.web_app || self.web_target || self.auto_lease || self.outside_web;
        let cap = if capped {
            HandsProfile::Smooth
        } else {
            HandsProfile::TrustedApp
        };
        self.stored.min(cap)
    }

    /// Whether a classified action runs without a card. `remembered`: a rule of the owner matches this very control.
    pub fn runs_unasked(self, facts: &HandsControlFacts<'_>, remembered: bool) -> bool {
        match classify_hands_action(facts) {
            HandsClass::Safe => true,
            HandsClass::Commit(CommitKind::Local, AskReason::Local)
                if self.effective() == HandsProfile::TrustedApp && means_what_it_says(facts) =>
            {
                true
            }
            _ => {
                remembered
                    && !self.outside_web
                    && !self.tripped
                    && may_remember(facts, self.web_app)
            }
        }
    }
}

/// No popover asks about something else here, and no button beside this one sends or deletes on Return: a "Save" there can
/// be the yes to more than saving.
fn means_what_it_says(facts: &HandsControlFacts<'_>) -> bool {
    facts.scope.role != "AXPopover"
        && !facts.scope.has_outward_default
        && !facts.scope.has_destructive_default
}

/// Whether the owner may be offered "Remember this button", and whether such a rule may match. Asked again on the live
/// control each time, so a button that moved into a dialog or next to a password field asks again. `web_app`: as
/// `AutonomyFacts::web_app`, where a page can draw the very same button.
pub fn may_remember(facts: &HandsControlFacts<'_>, web_app: bool) -> bool {
    // An "Apply" that nothing else names is many buttons.
    let named = !facts.identifier.is_empty()
        || !facts.action_id.is_empty()
        || facts.scope.container_identified;
    let local_or_unknown = match classify_hands_action(facts) {
        HandsClass::Commit(CommitKind::Local, AskReason::Local) => true,
        HandsClass::Commit(CommitKind::Unknown, AskReason::UnknownControl) => named,
        _ => false,
    };
    let payment = |p: PaymentEvidence| p.amount || p.has_any_evidence();
    let labels = human_facing_labels(facts);
    local_or_unknown
        && !web_app
        // A value or an option changes from one time to the next, so a yes to one says nothing about the other.
        && matches!(facts.verb, HandsVerbKind::Press | HandsVerbKind::Menu)
        && !facts.is_default_button
        // The same "Continue" answers another question in another dialog.
        && !facts.scope.in_sheet_or_dialog()
        && means_what_it_says(facts)
        && !facts.scope.in_web_content
        && !facts.scope.secure_field
        && !payment(facts.scope.payment)
        && !payment(facts.scope.rest_payment)
        && !labels.into_iter().any(has_weak_pay_signal)
        && labels.into_iter().any(|l| !l.trim().is_empty())
}
