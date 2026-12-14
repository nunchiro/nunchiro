//! Pure witnessed browser Step, Lease, and Pay decision classifier (ADR 0003).
//!
//! Zero filesystem, process, network, or JSON library dependencies: callers extract witness
//! evidence and compute the SHA-256 state hash outside the kernel and pass closed facts here.
use alloc::{
    format,
    string::{String, ToString},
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

/// Pure risk classification for a Mac-app AX verb before execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandsActionClass {
    /// Non-commit interactive action permitted under an active per-app lease.
    Safe,
    /// State-mutating, outward, or destructive commit requiring a witnessed Step card.
    Commit,
    /// Payment-capable control: ALWAYS Tier 1 Handoff (never a Yes button anywhere).
    Pay,
}

/// Pure witness metadata extracted from a live Mac app element or menu item before execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HandsControlFacts<'a> {
    pub verb: HandsVerbKind,
    pub role: &'a str,
    pub title: &'a str,
    pub label: &'a str,
    pub description: &'a str,
    pub identifier: &'a str,
    pub window_title: &'a str,
    pub is_default_button: bool,
    /// Whether the enclosing window or sheet contains a money amount or payment-field hint.
    pub pay_context: bool,
    /// Whether the bounded enclosing window/sheet AX walk truncated before inspecting all nodes.
    pub truncated: bool,
    /// Text being written by a `SetValue` verb (checked for newline submit bypass).
    pub value_text: Option<&'a str>,
    /// Selected option text for `Select` verbs (classified alongside the target control).
    pub option: Option<&'a str>,
    /// Menu bar path segments for `Menu` verbs.
    pub menu_path: &'a [&'a str],
}

fn is_invisible_or_format(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{0300}'..='\u{036F}'
    )
}

fn fold_latin_diacritic(ch: char, out: &mut String) {
    match ch {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => out.push('e'),
        'í' | 'ì' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => out.push('i'),
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ŏ' | 'ő' => out.push('o'),
        'ú' | 'ù' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => out.push('u'),
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => out.push('c'),
        'ñ' | 'ń' | 'ņ' | 'ň' => out.push('n'),
        'ý' | 'ÿ' | 'ŷ' => out.push('y'),
        'ś' | 'ŝ' | 'ş' | 'š' => out.push('s'),
        'ź' | 'ż' | 'ž' => out.push('z'),
        'ł' | 'ĺ' | 'ļ' | 'ľ' => out.push('l'),
        'ř' | 'ŕ' | 'ŗ' => out.push('r'),
        'ť' | 'ţ' | 'ŧ' => out.push('t'),
        'ď' | 'đ' => out.push('d'),
        'ğ' | 'ĝ' | 'ġ' | 'ģ' => out.push('g'),
        'ß' => out.push_str("ss"),
        'æ' => out.push_str("ae"),
        'œ' => out.push_str("oe"),
        other => out.push(other),
    }
}

/// Normalizes text before classification: strips invisible/format/combining marks, folds
/// fullwidth ASCII and fullwidth currency symbols, lowercases, and folds common Latin diacritics.
fn normalize_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for raw in text.chars() {
        if is_invisible_or_format(raw) {
            continue;
        }
        let folded_width = match raw {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(raw as u32 - 0xFEE0).unwrap_or(raw),
            '\u{3000}' => ' ',
            '￥' => '¥',
            '￦' => '₩',
            '￡' => '£',
            '￠' => '¢',
            other => other,
        };
        for lc in folded_width.to_lowercase() {
            fold_latin_diacritic(lc, &mut out);
        }
    }
    out
}

fn ascii_words(text: &str) -> alloc::vec::Vec<String> {
    let mut words = alloc::vec::Vec::new();
    let mut cur = String::new();
    let chars: alloc::vec::Vec<char> = text.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch.to_ascii_lowercase());
        } else if matches!(ch, '\'' | '\u{2019}')
            && !cur.is_empty()
            && chars.get(i + 1).is_some_and(char::is_ascii_alphabetic)
        {
            // Collapse intra-word contractions like "don't" -> "dont" so negations match reliably.
            continue;
        } else if !cur.is_empty() {
            words.push(core::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

fn has_ascii_phrase(words: &[String], phrase: &[&str]) -> bool {
    if phrase.is_empty() || words.len() < phrase.len() {
        return false;
    }
    words
        .windows(phrase.len())
        .any(|win| win.iter().zip(phrase).all(|(a, b)| a == b))
}

fn is_currency_symbol(ch: char) -> bool {
    matches!(ch, '$' | '€' | '£' | '¥' | '₩' | '₹' | '¢')
}

/// Returns `true` when `text` contains a money amount such as `$49.99`, `19,99 €`, `₩40,000`,
/// `CHF 20.00`, `12 EUR`, or `49 zł`.
pub fn has_money_amount(text: &str) -> bool {
    const CODES: &[&str] = &[
        "usd", "eur", "gbp", "jpy", "krw", "cad", "aud", "chf", "cny", "inr", "pln", "sek", "nok",
        "dkk", "czk", "huf", "brl", "mxn", "hkd", "sgd", "nzd", "zar",
    ];
    let norm = normalize_text(text);
    let chars: alloc::vec::Vec<char> = norm.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if is_currency_symbol(ch) {
            let next = chars.get(i + 1).copied();
            let next2 = chars.get(i + 2).copied();
            let prev = i.checked_sub(1).and_then(|j| chars.get(j).copied());
            let prev2 = i.checked_sub(2).and_then(|j| chars.get(j).copied());
            let digit_after = next.is_some_and(|c| c.is_ascii_digit())
                || (next.is_some_and(char::is_whitespace)
                    && next2.is_some_and(|c| c.is_ascii_digit()));
            let digit_before = prev.is_some_and(|c| c.is_ascii_digit())
                || (prev.is_some_and(char::is_whitespace)
                    && prev2.is_some_and(|c| c.is_ascii_digit()));
            if digit_after || digit_before {
                return true;
            }
        }
        if matches!(ch, '원' | '円' | '元')
            && i.checked_sub(1)
                .and_then(|j| chars.get(j).copied())
                .is_some_and(|c| c.is_ascii_digit() || c.is_whitespace())
            && chars[..i].iter().rev().take(3).any(char::is_ascii_digit)
        {
            return true;
        }
    }
    let orig_lower = text.to_lowercase();
    if orig_lower.contains("zł") && norm.chars().any(|c| c.is_ascii_digit()) {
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

fn is_pay_word(word: &str) -> bool {
    const EXACT: &[&str] = &[
        "paid",
        "buy",
        "buys",
        "buying",
        "bought",
        "book",
        "books",
        "booked",
        "booking",
        "bookings",
        "order",
        "orders",
        "ordered",
        "ordering",
        "purchase",
        "purchases",
        "purchased",
        "purchasing",
        "subscribe",
        "subscribes",
        "subscribed",
        "subscribing",
        "subscription",
        "subscriptions",
        "checkout",
        "transfer",
        "transfers",
        "transferred",
        "transferring",
        "donate",
        "donates",
        "donated",
        "donating",
        "donation",
        "donations",
        "billing",
        "charge",
        "charges",
        "wallet",
        "remit",
        "remittance",
        "payer",
        "paiement",
        "achat",
        "ordina",
        "ordinare",
        "ordine",
        "ordini",
    ];
    if EXACT.contains(&word) {
        return true;
    }
    if word.starts_with("pay")
        || word.starts_with("zahl")
        || word.starts_with("bezahl")
        || word.starts_with("kauf")
        || word.starts_with("bestell")
        || word.starts_with("achet")
        || word.starts_with("compr")
        || word.starts_with("betal")
        || word.starts_with("abonn")
        || word.starts_with("suscrib")
        || word.starts_with("suscrip")
        || word.starts_with("assina")
        || (word.starts_with("command") && word != "command" && word != "commands")
    {
        return true;
    }
    if word.starts_with("pag") && !word.starts_with("page") && !word.starts_with("pagin") {
        return true;
    }
    false
}

/// Returns `true` when `text` signals a payment or purchase action (multi-language + currency).
pub fn has_pay_signal(text: &str) -> bool {
    let norm = normalize_text(text);
    if norm.trim().is_empty() {
        return false;
    }
    if has_money_amount(text) {
        return true;
    }
    const CJK_PAY: &[&str] = &[
        "결제",
        "구매",
        "주문",
        "송금",
        "이체",
        "구독",
        "후원",
        "청구",
        "충전",
        "支払い",
        "支払う",
        "購入",
        "注文",
        "送金",
        "振込",
        "決済",
        "課金",
        "購読",
        "チェックアウト",
        "付款",
        "支付",
        "购买",
        "下单",
        "转账",
        "订阅",
        "结账",
        "結帳",
        "購買",
        "下單",
        "轉帳",
        "訂閱",
    ];
    if CJK_PAY.iter().any(|tok| norm.contains(tok)) {
        return true;
    }
    if norm.contains("kauf") || norm.contains("bestell") || norm.contains("bezahl") {
        return true;
    }
    let words = ascii_words(&norm);
    if has_ascii_phrase(&words, &["check", "out"])
        || has_ascii_phrase(&words, &["place", "order"])
        || has_ascii_phrase(&words, &["apple", "pay"])
        || has_ascii_phrase(&words, &["google", "pay"])
        || has_ascii_phrase(&words, &["credit", "card"])
        || has_ascii_phrase(&words, &["debit", "card"])
    {
        return true;
    }
    words.iter().any(|w| is_pay_word(w))
}

pub fn has_payment_field_hint(text: &str) -> bool {
    let norm = normalize_text(text);
    const SUBSTRS: &[&str] = &[
        "cc-number",
        "cc-exp",
        "cc-csc",
        "cardnumber",
        "card_number",
        "securitycode",
        "security_code",
        "cvv",
        "cvc",
        "iban",
    ];
    if SUBSTRS.iter().any(|s| norm.contains(s)) {
        return true;
    }
    if norm.contains("카드번호") || norm.contains("카드 번호") || norm.contains("カード番号")
    {
        return true;
    }
    let words = ascii_words(&norm);
    has_ascii_phrase(&words, &["card", "number"])
        || has_ascii_phrase(&words, &["security", "code"])
        || has_ascii_phrase(&words, &["routing", "number"])
        || has_ascii_phrase(&words, &["bank", "account"])
        || has_ascii_phrase(&words, &["credit", "card"])
        || has_ascii_phrase(&words, &["debit", "card"])
}

const COMMIT_WORDS: &[&str] = &[
    "send",
    "sends",
    "sending",
    "sent",
    "post",
    "posts",
    "posted",
    "posting",
    "publish",
    "publishes",
    "published",
    "publishing",
    "delete",
    "deletes",
    "deleted",
    "deleting",
    "remove",
    "removes",
    "removed",
    "removing",
    "trash",
    "erase",
    "erases",
    "erased",
    "wipe",
    "destroy",
    "purge",
    "discard",
    "discards",
    "discarded",
    "discarding",
    "dont",
    "without",
    "never",
    "cancel",
    "cancels",
    "cancelled",
    "canceled",
    "cancelling",
    "canceling",
    "confirm",
    "confirms",
    "confirmed",
    "confirming",
    "submit",
    "submits",
    "submitted",
    "submitting",
    "continue",
    "complete",
    "place",
    "finish",
    "approve",
    "approves",
    "approved",
    "approving",
    "accept",
    "allow",
    "grant",
    "share",
    "shares",
    "shared",
    "sharing",
    "invite",
    "export",
    "exports",
    "print",
    "prints",
    "quit",
    "exit",
    "shutdown",
    "restart",
    "logout",
    "signout",
    "revoke",
    "reset",
    "overwrite",
    "replace",
    "merge",
    "deploy",
    "push",
    "uninstall",
    "format",
    "burn",
    "archive",
    "upload",
    "permanently",
    "envoyer",
    "supprimer",
    "confirmer",
    "publier",
    "quitter",
    "enviar",
    "eliminar",
    "confirmar",
    "publicar",
    "salir",
    "excluir",
    "sair",
    "senden",
    "beenden",
    "loschen",
    "bestatigen",
];

fn is_commit_word(word: &str) -> bool {
    COMMIT_WORDS.contains(&word)
}

/// Returns `true` when `text` signals a state-mutating, outward, or destructive commit action.
pub fn has_commit_signal(text: &str) -> bool {
    let norm = normalize_text(text);
    if norm.trim().is_empty() {
        return false;
    }
    const MULTI_COMMIT: &[&str] = &[
        "보내기",
        "전송",
        "삭제",
        "제거",
        "확인",
        "제출",
        "게시",
        "공유",
        "종료",
        "내보내기",
        "인쇄",
        "비우기",
        "送信",
        "削除",
        "確定",
        "確認",
        "投稿",
        "共有",
        "終了",
        "書き出し",
        "印刷",
        "发送",
        "删除",
        "确认",
        "提交",
        "发布",
        "分享",
        "退出",
        "导出",
        "打印",
        "傳送",
        "刪除",
        "確認",
        "發佈",
        "匯出",
        "列印",
        "loschen",
        "bestatigen",
    ];
    if MULTI_COMMIT.iter().any(|tok| norm.contains(tok)) {
        return true;
    }
    let words = ascii_words(&norm);
    if has_ascii_phrase(&words, &["empty", "trash"])
        || has_ascii_phrase(&words, &["move", "to", "trash"])
        || has_ascii_phrase(&words, &["shut", "down"])
        || has_ascii_phrase(&words, &["log", "out"])
        || has_ascii_phrase(&words, &["sign", "out"])
        || has_ascii_phrase(&words, &["clear", "all"])
        || has_ascii_phrase(&words, &["clear", "history"])
        || has_ascii_phrase(&words, &["close", "all"])
        || has_ascii_phrase(&words, &["do", "not"])
    {
        return true;
    }
    words.iter().any(|w| is_commit_word(w))
}

const HARMLESS_WORDS: &[&str] = &[
    "show",
    "hide",
    "more",
    "less",
    "next",
    "previous",
    "prev",
    "back",
    "forward",
    "open",
    "close",
    "expand",
    "collapse",
    "search",
    "find",
    "filter",
    "sort",
    "view",
    "see",
    "menu",
    "home",
    "help",
    "settings",
    "edit",
    "refresh",
    "reload",
    "load",
    "copy",
    "zoom",
    "play",
    "pause",
    "stop",
    "skip",
    "start",
    "dismiss",
    "toggle",
    "details",
    "info",
    "read",
    "reply",
    "save",
    "add",
    "select",
    "choose",
    "undo",
    "redo",
    "preview",
    "first",
    "last",
    "page",
    "tab",
    "options",
    "language",
    "theme",
    "new",
    "bold",
    "italic",
    "underline",
    "sidebar",
    "inspector",
    "larger",
    "smaller",
    "minimize",
    "wrap",
    "fold",
    "unfold",
];

const HARMLESS_STOP_WORDS: &[&str] = &[
    "the", "a", "an", "to", "of", "in", "on", "for", "by", "at", "it", "this", "up", "down",
    "left", "right",
];

/// Strict harmless-label check: EVERY non-stop word must be in `HARMLESS_WORDS`, at least one word
/// must be in `HARMLESS_WORDS`, and any non-ASCII alphabetic/ideographic character fails closed.
fn is_strictly_harmless(text: &str) -> bool {
    let norm = normalize_text(text);
    if norm.trim().is_empty() {
        return false;
    }
    if norm.chars().any(|c| !c.is_ascii() && c.is_alphabetic()) {
        return false;
    }
    let words = ascii_words(&norm);
    if words.is_empty() {
        return false;
    }
    if words.as_slice() == ["got", "it"] || words.as_slice() == ["actual", "size"] {
        return true;
    }
    let mut saw_harmless = false;
    for w in &words {
        if HARMLESS_WORDS.contains(&w.as_str()) {
            saw_harmless = true;
        } else if HARMLESS_STOP_WORDS.contains(&w.as_str()) || w.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        } else {
            return false;
        }
    }
    saw_harmless
}

fn is_button_like_role(role: &str) -> bool {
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

/// Tiny explicit set of purely navigational/layout Press roles that do not require an English
/// harmless label when no commit, pay, or pay-context signal is present.
fn is_tiny_safe_press_role(role: &str) -> bool {
    matches!(
        role,
        "AXDisclosureTriangle" | "AXTab" | "AXSlider" | "AXIncrementor"
    )
}

fn any_pay_in_control(facts: &HandsControlFacts<'_>) -> bool {
    [
        facts.title,
        facts.label,
        facts.description,
        facts.identifier,
    ]
    .into_iter()
    .chain(facts.option)
    .chain(facts.menu_path.iter().copied())
    .any(has_pay_signal)
}

fn any_commit_in_control(facts: &HandsControlFacts<'_>) -> bool {
    [
        facts.title,
        facts.label,
        facts.description,
        facts.identifier,
    ]
    .into_iter()
    .chain(facts.option)
    .chain(facts.menu_path.iter().copied())
    .any(has_commit_signal)
}

fn visible_label<'a>(facts: &'a HandsControlFacts<'a>) -> &'a str {
    [facts.label, facts.title, facts.description]
        .into_iter()
        .find(|s| !s.trim().is_empty())
        .unwrap_or("")
}

/// Classifies a Mac-app Hands verb using the canonical Pay and Commit lexicons (fail-closed).
pub fn classify_hands_action(facts: &HandsControlFacts<'_>) -> HandsActionClass {
    if facts.verb == HandsVerbKind::Scroll {
        return HandsActionClass::Safe;
    }
    if any_pay_in_control(facts) {
        return HandsActionClass::Pay;
    }
    let in_pay_context = facts.pay_context || facts.truncated || has_pay_signal(facts.window_title);
    if facts.verb == HandsVerbKind::SetValue {
        if facts.truncated {
            return HandsActionClass::Pay;
        }
        if [
            facts.title,
            facts.label,
            facts.description,
            facts.identifier,
        ]
        .into_iter()
        .any(has_payment_field_hint)
        {
            return HandsActionClass::Pay;
        }
        let has_newline = facts
            .value_text
            .is_some_and(|v| v.contains('\r') || v.contains('\n'));
        let target_commits = facts.is_default_button
            || is_button_like_role(facts.role)
            || any_commit_in_control(facts);
        if has_newline || target_commits {
            return if in_pay_context
                || (target_commits && facts.value_text.is_some_and(has_pay_signal))
            {
                HandsActionClass::Pay
            } else {
                HandsActionClass::Commit
            };
        }
        return HandsActionClass::Safe;
    }
    if in_pay_context
        && (facts.is_default_button
            || any_commit_in_control(facts)
            || is_button_like_role(facts.role)
            || matches!(facts.verb, HandsVerbKind::Menu | HandsVerbKind::Select)
            || facts.truncated)
    {
        return HandsActionClass::Pay;
    }
    if facts.is_default_button || any_commit_in_control(facts) {
        return HandsActionClass::Commit;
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
            let all_harmless = !segments.is_empty()
                && segments
                    .iter()
                    .all(|seg| !seg.trim().is_empty() && is_strictly_harmless(seg));
            if all_harmless {
                HandsActionClass::Safe
            } else {
                HandsActionClass::Commit
            }
        }
        HandsVerbKind::Press => {
            let visible = visible_label(facts);
            if is_tiny_safe_press_role(facts.role) {
                if in_pay_context && !is_strictly_harmless(visible) {
                    HandsActionClass::Pay
                } else {
                    HandsActionClass::Safe
                }
            } else if !is_strictly_harmless(visible) {
                if in_pay_context {
                    HandsActionClass::Pay
                } else {
                    HandsActionClass::Commit
                }
            } else {
                HandsActionClass::Safe
            }
        }
        HandsVerbKind::Select => {
            let opt = facts.option.unwrap_or("").trim();
            if opt.is_empty() || !is_strictly_harmless(opt) {
                HandsActionClass::Commit
            } else {
                HandsActionClass::Safe
            }
        }
        HandsVerbKind::SetValue | HandsVerbKind::Scroll => unreachable!(),
    }
}

/// Evaluates a Mac-app Hands verb through the canonical `decide_step()` state machine.
pub fn decide_hands_step(
    facts: &HandsControlFacts<'_>,
    state_hash: &str,
    owner_witness: Option<&str>,
) -> StepDecision {
    let (commit, pay) = match classify_hands_action(facts) {
        HandsActionClass::Safe => (false, false),
        HandsActionClass::Commit => (true, false),
        HandsActionClass::Pay => (true, true),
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
