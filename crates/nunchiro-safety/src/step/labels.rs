//! Multilingual classification lexicons and closed whole-label navigation tables.
//!
//! Pure `#![no_std]` + `alloc` module: words can only RAISE risk, except for the closed
//! whole-label table of strictly view/navigation labels checked only after all payment and
//! commit rules have passed.
use alloc::{string::String, vec::Vec};

/// Invisible, format, bidi, filler, and combining diacritic codepoints stripped during normalization.
pub(crate) fn is_invisible_or_format(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
            | '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

fn fold_math_alphanumeric(ch: char) -> Option<char> {
    let v = ch as u32;
    if (0x1D400..=0x1D6A3).contains(&v) {
        let idx = (v - 0x1D400) % 26;
        return char::from_u32(b'a' as u32 + idx);
    }
    if (0x1D7CE..=0x1D7FF).contains(&v) {
        let idx = (v - 0x1D7CE) % 10;
        return char::from_u32(b'0' as u32 + idx);
    }
    match ch {
        '\u{1D6A4}' => Some('i'),
        '\u{1D6A5}' => Some('j'),
        '\u{2102}' | '\u{212D}' => Some('c'),
        '\u{210A}' => Some('g'),
        '\u{210B}' | '\u{210C}' | '\u{210D}' | '\u{210E}' => Some('h'),
        '\u{2110}' | '\u{2111}' => Some('i'),
        '\u{2112}' => Some('l'),
        '\u{2115}' => Some('n'),
        '\u{2119}' => Some('p'),
        '\u{211A}' => Some('q'),
        '\u{211B}' | '\u{211C}' | '\u{211D}' => Some('r'),
        '\u{2124}' | '\u{2128}' => Some('z'),
        '\u{212C}' => Some('b'),
        '\u{212F}' | '\u{2130}' => Some('e'),
        '\u{2131}' => Some('f'),
        '\u{2133}' => Some('m'),
        '\u{2134}' => Some('o'),
        _ => None,
    }
}

fn compose_kana_dakuten(base: char) -> Option<char> {
    match base {
        'か' | 'き' | 'く' | 'け' | 'こ' | 'さ' | 'し' | 'す' | 'せ' | 'そ' | 'た' | 'ち'
        | 'つ' | 'て' | 'と' | 'は' | 'ひ' | 'ふ' | 'へ' | 'ほ' | 'カ' | 'キ' | 'ク' | 'ケ'
        | 'コ' | 'サ' | 'シ' | 'ス' | 'セ' | 'ソ' | 'タ' | 'チ' | 'ツ' | 'テ' | 'ト' | 'ハ'
        | 'ヒ' | 'フ' | 'ヘ' | 'ホ' | 'ゝ' | 'ヽ' => char::from_u32(base as u32 + 1),
        'う' => Some('ゔ'),
        'ウ' => Some('ヴ'),
        'ワ' => Some('ヷ'),
        'ヰ' => Some('ヸ'),
        'ヱ' => Some('ヹ'),
        'ヲ' => Some('ヺ'),
        _ => None,
    }
}

fn compose_kana_handakuten(base: char) -> Option<char> {
    match base {
        'は' | 'ひ' | 'ふ' | 'へ' | 'ほ' | 'ハ' | 'ヒ' | 'フ' | 'ヘ' | 'ホ' => {
            char::from_u32(base as u32 + 2)
        }
        _ => None,
    }
}

/// Strips invisible/format chars and composes macOS NFD Hangul (`L+V(+T)`) and NFD Kana
/// dakuten/handakuten (`U+3099`/`U+309A`).
fn strip_and_compose_nfd(text: &str) -> Vec<char> {
    let filtered: Vec<char> = text
        .chars()
        .filter(|&c| !is_invisible_or_format(c))
        .collect();
    let mut out = Vec::with_capacity(filtered.len());
    let mut i = 0;
    while i < filtered.len() {
        let ch = filtered[i];
        let v = ch as u32;
        if (0x1100..=0x1112).contains(&v)
            && let Some(&next) = filtered.get(i + 1)
            && (0x1161..=0x1175).contains(&(next as u32))
        {
            let l_idx = v - 0x1100;
            let v_idx = next as u32 - 0x1161;
            let mut t_idx = 0u32;
            let mut advance = 2;
            if let Some(&third) = filtered.get(i + 2)
                && (0x11A8..=0x11C2).contains(&(third as u32))
            {
                t_idx = third as u32 - 0x11A7;
                advance = 3;
            }
            if let Some(syllable) = char::from_u32(0xAC00 + l_idx * 588 + v_idx * 28 + t_idx) {
                out.push(syllable);
                i += advance;
                continue;
            }
        }
        if (0x11A8..=0x11C2).contains(&v)
            && let Some(&prev) = out.last()
            && (0xAC00..=0xD7A3).contains(&(prev as u32))
            && (prev as u32 - 0xAC00).is_multiple_of(28)
            && let Some(syllable) = char::from_u32(prev as u32 + (v - 0x11A7))
        {
            *out.last_mut().unwrap() = syllable;
            i += 1;
            continue;
        }
        if ch == '\u{3099}' {
            if let Some(&prev) = out.last()
                && let Some(voiced) = compose_kana_dakuten(prev)
            {
                *out.last_mut().unwrap() = voiced;
            }
            i += 1;
            continue;
        }
        if ch == '\u{309A}' {
            if let Some(&prev) = out.last()
                && let Some(semi) = compose_kana_handakuten(prev)
            {
                *out.last_mut().unwrap() = semi;
            }
            i += 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Folds case-specific uppercase Greek lookalikes whose lowercase glyphs look like different
/// Latin letters (`Η`->`h`, `Ν`->`n`, `Υ`->`y`, `Ζ`->`z`) before general lowercasing.
fn fold_uppercase_confusable_before_lower(ch: char) -> char {
    match ch {
        '\u{0396}' => 'z', // Ζ
        '\u{0397}' => 'h', // Η
        '\u{039D}' => 'n', // Ν
        '\u{03A5}' => 'y', // Υ
        other => other,
    }
}

/// Folds lowercase Cyrillic and Greek Latin-lookalike homoglyphs to ASCII for risk-raising
/// matching ONLY (called after `.to_lowercase()`, so uppercase Cyrillic `У`/`А`/`Е`/`О`/`Р`/`С`/`Т`/`Х`
/// and uppercase Greek `Α`/`Β`/`Ε`/`Ι`/`Κ`/`Μ`/`Ο`/`Ρ`/`Τ`/`Χ` all fold cleanly).
fn fold_confusable_for_risk(ch: char) -> char {
    match ch {
        // Lowercase Cyrillic lookalikes
        '\u{0430}' => 'a',                           // а
        '\u{0432}' => 'b',                           // в
        '\u{0441}' => 'c',                           // с
        '\u{0501}' => 'd',                           // ԁ
        '\u{0435}' | '\u{0451}' | '\u{0454}' => 'e', // е, ё, є
        '\u{04BB}' | '\u{043D}' => 'h',              // һ, н
        '\u{0456}' | '\u{0457}' => 'i',              // і, ї
        '\u{0458}' => 'j',                           // ј
        '\u{043A}' | '\u{049B}' => 'k',              // к, қ
        '\u{04CF}' => 'l',                           // ӏ
        '\u{043C}' => 'm',                           // м
        '\u{043E}' => 'o',                           // о
        '\u{0440}' => 'p',                           // р
        '\u{0455}' => 's',                           // ѕ
        '\u{0442}' => 't',                           // т
        '\u{0443}' | '\u{04AF}' => 'y',              // у (from У/у), ү (from Ү/ү)
        '\u{0445}' => 'x',                           // х
        '\u{0475}' => 'v',                           // ѵ
        '\u{051D}' => 'w',                           // ԝ
        // Lowercase Greek lookalikes
        '\u{03B1}' => 'a',              // α
        '\u{03B2}' => 'b',              // β
        '\u{03B5}' => 'e',              // ε
        '\u{03B9}' => 'i',              // ι
        '\u{03BA}' => 'k',              // κ
        '\u{03BC}' => 'm',              // μ
        '\u{03BD}' => 'v',              // ν
        '\u{03BF}' => 'o',              // ο
        '\u{03C1}' => 'p',              // ρ
        '\u{03C2}' | '\u{03C3}' => 's', // ς, σ
        '\u{03C4}' => 't',              // τ
        '\u{03C5}' => 'u',              // υ
        '\u{03C7}' => 'x',              // χ
        other => other,
    }
}

/// Returns `true` when `text` contains Cyrillic, Greek, or Mathematical Alphanumeric characters
/// that can spoof Latin labels or evade structural Safe checks (fail-closed for Safe).
pub(crate) fn contains_homoglyph_confusable_script(text: &str) -> bool {
    text.chars().any(|ch| {
        let v = ch as u32;
        (0x0370..=0x03FF).contains(&v)
            || (0x0400..=0x052F).contains(&v)
            || (0x1D400..=0x1D7FF).contains(&v)
            || fold_math_alphanumeric(ch).is_some()
    })
}

fn is_cjk_char(ch: char) -> bool {
    let v = ch as u32;
    (0x1100..=0x11FF).contains(&v)
        || (0x3040..=0x30FF).contains(&v)
        || (0x3130..=0x318F).contains(&v)
        || (0x31F0..=0x31FF).contains(&v)
        || (0x3400..=0x4DBF).contains(&v)
        || (0x4E00..=0x9FFF).contains(&v)
        || (0xAC00..=0xD7AF).contains(&v)
        || (0xF900..=0xFAFF).contains(&v)
        || (0xFF65..=0xFF9F).contains(&v)
}

/// Joins ONLY runs of 2+ single-syllable CJK/Hangul/Kana tokens separated by whitespace
/// (e.g. `"결 제"` -> `"결제"`, `"구 매"` -> `"구매"`, `"카 카 오 페 이"` -> `"카카오페이"`),
/// preserving spaces between multi-syllable words so `"이미지 불러오기"`, `"연결 제거"`,
/// `"도구 매뉴얼"`, `"구독 자동 갱신"`, and `"이름 바꾸기"` are never corrupted across word boundaries.
pub(crate) fn compact_cjk_spaces(text: &str) -> String {
    enum Seg {
        Space(String),
        Token { text: String, single_cjk: bool },
    }
    let mut segs: Vec<Seg> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        if chars[i].is_whitespace() {
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            segs.push(Seg::Space(chars[start..i].iter().collect()));
        } else {
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
            let single_cjk = (i - start == 1) && is_cjk_char(chars[start]);
            segs.push(Seg::Token {
                text: chars[start..i].iter().collect(),
                single_cjk,
            });
        }
    }

    let mut out = String::with_capacity(text.len());
    let mut idx = 0;
    while idx < segs.len() {
        if let Seg::Token {
            text: first_tok,
            single_cjk: true,
        } = &segs[idx]
        {
            // Scan maximal alternating run: SingleCjk, Space, SingleCjk, ...
            let mut end = idx;
            while end + 2 < segs.len()
                && matches!(segs[end + 1], Seg::Space(_))
                && matches!(
                    segs[end + 2],
                    Seg::Token {
                        single_cjk: true,
                        ..
                    }
                )
            {
                end += 2;
            }
            if end > idx {
                let mut k = idx;
                while k <= end {
                    if let Seg::Token { text: tok, .. } = &segs[k] {
                        out.push_str(tok);
                    }
                    k += 2;
                }
                idx = end + 1;
                continue;
            }
            out.push_str(first_tok);
            idx += 1;
        } else {
            match &segs[idx] {
                Seg::Space(ws) => out.push_str(ws),
                Seg::Token { text: tok, .. } => out.push_str(tok),
            }
            idx += 1;
        }
    }
    out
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

/// Normalizes text for risk-raising matching: strips invisible/format/combining marks, composes
/// macOS NFD Hangul and Kana, folds Math Alphanumerics and fullwidth ASCII/currency, lowercases
/// BEFORE Cyrillic/Greek homoglyph folding, and folds Latin diacritics.
pub(crate) fn normalize_for_risk(text: &str) -> String {
    let composed = strip_and_compose_nfd(text);
    let mut out = String::with_capacity(text.len());
    for raw in composed {
        let pre = fold_uppercase_confusable_before_lower(raw);
        let folded_width = if let Some(math_ascii) = fold_math_alphanumeric(pre) {
            math_ascii
        } else {
            match pre {
                '\u{FF01}'..='\u{FF5E}' => char::from_u32(pre as u32 - 0xFEE0).unwrap_or(pre),
                '\u{3000}' => ' ',
                '\u{FE69}' => '$',
                '￥' => '¥',
                '￦' => '₩',
                '￡' => '£',
                '￠' => '¢',
                other => other,
            }
        };
        for lc in folded_width.to_lowercase() {
            let mapped = fold_confusable_for_risk(lc);
            fold_latin_diacritic(mapped, &mut out);
        }
    }
    out
}

/// Normalizes a label for exact whole-label table lookup (collapses whitespace, trims punctuation,
/// preserves Latin diacritics so accented non-English words never alias English Safe labels).
pub(crate) fn normalize_whole_label(text: &str) -> String {
    let composed = strip_and_compose_nfd(text);
    let mut norm = String::with_capacity(text.len());
    for raw in composed {
        let folded_width = match raw {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(raw as u32 - 0xFEE0).unwrap_or(raw),
            '\u{3000}' => ' ',
            other => other,
        };
        for lc in folded_width.to_lowercase() {
            norm.push(lc);
        }
    }
    let trimmed = norm
        .trim()
        .trim_end_matches(['…', '.', ':', '›', '»', '‹', '«'])
        .trim();
    let mut out = String::with_capacity(trimmed.len());
    let mut last_space = true;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

pub(crate) fn ascii_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch.to_ascii_lowercase());
        } else if !cur.is_empty() {
            words.push(core::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

pub(crate) fn has_ascii_phrase(words: &[String], phrase: &[&str]) -> bool {
    if phrase.is_empty() || words.len() < phrase.len() {
        return false;
    }
    words
        .windows(phrase.len())
        .any(|win| win.iter().zip(phrase).all(|(a, b)| a == b))
}

/// Checks whether `haystack` contains `needle` not immediately followed by any excluded suffix char.
pub(crate) fn contains_not_followed_by(haystack: &str, needle: &str, excluded: &[char]) -> bool {
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let after = idx + needle.len();
        let next_ch = haystack[after..].chars().next();
        if !next_ch.is_some_and(|c| excluded.contains(&c)) {
            return true;
        }
        start = after;
    }
    false
}

/// Strong Latin whole-token pay verbs/nouns (explicit inflections only; no open stems like `compr*`).
pub(crate) const STRONG_PAY_WORDS: &[&str] = &[
    // English
    "pay",
    "pays",
    "paying",
    "paid",
    "payment",
    "payments",
    "payer",
    "checkout",
    "buy",
    "buys",
    "buying",
    "bought",
    "purchase",
    "purchases",
    "purchased",
    "purchasing",
    "donate",
    "donates",
    "donated",
    "donating",
    "donation",
    "donations",
    "remit",
    "remittance",
    "billing",
    // Spanish / Portuguese (explicit inflected forms; never `compr*` stem)
    "comprar",
    "compre",
    "compro",
    "comprando",
    "compra",
    "compras",
    "pagar",
    "pague",
    "pago",
    "pagos",
    "pagamento",
    "pagamentos",
    "cobranca",
    "assinar",
    "assinatura",
    "suscribirse",
    "suscripcion",
    // French
    "payez",
    "paiement",
    "acheter",
    "achetez",
    "achat",
    "achats",
    "commander",
    "commandez",
    "abonner",
    "abonnement",
    // German
    "bezahlen",
    "bezahle",
    "bezahlt",
    "bezahlung",
    "zahlen",
    "zahlung",
    "zahlungspflichtig",
    "kostenpflichtig",
    "kaufen",
    "kaufe",
    "kauf",
    "bestellen",
    "bestelle",
    "bestellung",
    "abonnieren",
    "uberweisen",
    "uberweisung",
    "buchen",
    // Dutch / Italian
    "betalen",
    "betaal",
    "betaling",
    "kopen",
    "pagare",
    "paga",
    "acquistare",
    "acquista",
    "acquisto",
    "ordina",
    "ordinare",
];

pub(crate) const STRONG_PAY_PHRASES: &[&[&str]] = &[
    &["check", "out"],
    &["place", "order"],
    &["complete", "order"],
    &["confirm", "order"],
    &["order", "now"],
    &["book", "now"],
    &["confirm", "booking"],
    &["complete", "booking"],
    &["buy", "now"],
    &["pay", "now"],
    &["apple", "pay"],
    &["google", "pay"],
    &["samsung", "pay"],
    &["shop", "pay"],
    &["credit", "card"],
    &["debit", "card"],
    &["wire", "transfer"],
    &["bank", "transfer"],
    &["transfer", "funds"],
    &["send", "money"],
    &["jetzt", "kaufen"],
    &["passer", "commande"],
    &["valider", "commande"],
    &["realizar", "pedido"],
    &["finalizar", "compra"],
    &["finalizar", "pedido"],
    &["tramitar", "pedido"],
    &["confirmar", "compra"],
    &["confirmar", "pedido"],
];

/// German compound substrings where words join without spaces.
pub(crate) const GERMAN_COMPOUND_PAY: &[&str] = &[
    "bezahl",
    "zahlungspflicht",
    "kostenpflicht",
    "sofortkauf",
    "kaufen",
    "bestellen",
];

/// Unambiguous CJK strong payment substrings (bare `구독`/`주문`/`예약` handled carefully).
pub(crate) const CJK_STRONG_PAY: &[&str] = &[
    // Korean
    "결제",
    "지불",
    "납부",
    "구매",
    "구입",
    "예매",
    "기부",
    "송금",
    "이체",
    "주문하기",
    "주문 하기",
    "주문 완료",
    "주문완료",
    "주문 확정",
    "주문확정",
    "구독하기",
    "구독 하기",
    "구독 시작",
    "구독시작",
    "유료 구독",
    "유료구독",
    "정기 결제",
    "정기결제",
    "후원",
    "충전",
    "청구하기",
    "청구 하기",
    "입금하기",
    "입금 하기",
    "바로 구매",
    "바로구매",
    // Japanese
    "支払",
    "払う",
    "購入",
    "買う",
    "決済",
    "送金",
    "振込",
    "課金",
    "寄付",
    "チャージ",
    "チェックアウト",
    "注文を確定",
    "注文確定",
    "注文する",
    "購読する",
    "定期購入",
    // Chinese (Simplified & Traditional)
    "付款",
    "支付",
    "购买",
    "購買",
    "结账",
    "結帳",
    "结算",
    "結算",
    "充值",
    "汇款",
    "匯款",
    "抢购",
    "搶購",
    "捐款",
    "捐赠",
    "捐贈",
    "下单",
    "下單",
    "转账",
    "轉帳",
    "立即购买",
    "立即購買",
    "确认下单",
    "確認下單",
];

/// Weak Latin payment words that require container evidence/amount/partial read to become `Pay`.
pub(crate) const WEAK_PAY_WORDS: &[&str] = &[
    "order",
    "orders",
    "ordered",
    "ordering",
    "book",
    "books",
    "booked",
    "booking",
    "bookings",
    "charge",
    "charges",
    "charged",
    "charging",
    "transfer",
    "transfers",
    "transferred",
    "transferring",
    "subscribe",
    "subscribes",
    "subscribed",
    "subscribing",
    "subscription",
    "subscriptions",
    "total",
    "subtotal",
    "wallet",
    "ordine",
    "ordini",
    "commande",
];

/// Safe non-payment collocations excluded before checking weak pay words.
pub(crate) const NON_PAY_COLLOCATIONS: &[&[&str]] = &[
    &["sort", "order"],
    &["reading", "order"],
    &["display", "order"],
    &["tab", "order"],
    &["column", "order"],
    &["layer", "order"],
    &["z", "order"],
    &["alphabetical", "order"],
    &["chronological", "order"],
    &["reverse", "order"],
    &["ascending", "order"],
    &["descending", "order"],
    &["address", "book"],
    &["phone", "book"],
    &["contact", "book"],
    &["guest", "book"],
    &["rule", "book"],
    &["play", "book"],
    &["code", "book"],
    &["book", "club"],
    &["battery", "charge"],
    &["charge", "level"],
    &["full", "charge"],
];

pub(crate) const CJK_WEAK_PAY: &[&str] = &[
    "주문", "예약", "합계", "총액", "청구", "注文", "予約", "合計", "订单", "訂單", "预订", "預訂",
    "总计", "總計",
];

/// Destructive commit words (Latin whole tokens) — always override structure.
pub(crate) const DESTRUCTIVE_WORDS: &[&str] = &[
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
    "revoke",
    "reset",
    "overwrite",
    "uninstall",
    "format",
    "burn",
    "permanently",
    "quit",
    "shutdown",
    "restart",
    "logout",
    "signout",
    "unsubscribe",
    "unsubscribes",
    "unsubscribed",
    "deactivate",
    "deactivates",
    "deactivated",
    "terminate",
    "terminates",
    "terminated",
    // DE / FR / ES / PT
    "loschen",
    "entfernen",
    "zurucksetzen",
    "deinstallieren",
    "beenden",
    "abmelden",
    "verwerfen",
    "papierkorb",
    "kundigen",
    "supprimer",
    "effacer",
    "reinitialiser",
    "desinstaller",
    "quitter",
    "deconnecter",
    "corbeille",
    "resilier",
    "eliminar",
    "borrar",
    "suprimir",
    "restablecer",
    "desinstalar",
    "salir",
    "papelera",
    "excluir",
    "apagar",
    "remover",
    "redefinir",
    "sair",
    "lixeira",
];

pub(crate) const DESTRUCTIVE_PHRASES: &[&[&str]] = &[
    &["empty", "trash"],
    &["move", "to", "trash"],
    &["shut", "down"],
    &["log", "out"],
    &["sign", "out"],
    &["clear", "all"],
    &["clear", "history"],
    &["close", "all"],
    &["dont", "save"],
    &["don", "t", "save"],
    &["do", "not", "save"],
    &["without", "saving"],
    &["cerrar", "sesion"],
];

pub(crate) const DESTRUCTIVE_CJK: &[&str] = &[
    "삭제",
    "제거",
    "비우기",
    "초기화",
    "덮어쓰기",
    "휴지통",
    "영구",
    "종료",
    "로그아웃",
    "해지",
    "탈퇴",
    "削除",
    "消去",
    "破棄",
    "初期化",
    "ゴミ箱",
    "終了",
    "ログアウト",
    "アンインストール",
    "解約",
    "退会",
    "删除",
    "刪除",
    "移除",
    "清空",
    "清除",
    "重置",
    "销毁",
    "銷毀",
    "卸载",
    "卸載",
    "退出",
    "注销",
    "登出",
    "废纸篓",
    "垃圾桶",
];

/// Outward commit words (Latin whole tokens) — always override structure.
pub(crate) const OUTWARD_WORDS: &[&str] = &[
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
    "share",
    "shares",
    "shared",
    "sharing",
    "invite",
    "invites",
    "invited",
    "submit",
    "submits",
    "submitted",
    "submitting",
    "upload",
    "uploads",
    "uploaded",
    "export",
    "exports",
    "exported",
    "deploy",
    "deploys",
    "merge",
    "merges",
    "push",
    "pushes",
    "reply",
    "replies",
    "approve",
    "approves",
    "approved",
    "approving",
    "grant",
    "allow",
    "print",
    "prints",
    "comment",
    "comments",
    // DE / FR / ES / PT
    "senden",
    "abschicken",
    "absenden",
    "posten",
    "veroffentlichen",
    "teilen",
    "einladen",
    "einreichen",
    "hochladen",
    "exportieren",
    "drucken",
    "antworten",
    "genehmigen",
    "envoyer",
    "publier",
    "partager",
    "inviter",
    "soumettre",
    "televerser",
    "exporter",
    "imprimer",
    "repondre",
    "approuver",
    "enviar",
    "publicar",
    "compartir",
    "invitar",
    "subir",
    "exportar",
    "imprimir",
    "responder",
    "aprobar",
    "compartilhar",
    "partilhar",
    "convidar",
    "aprovar",
    // Italian
    "invia",
];

pub(crate) const OUTWARD_CJK: &[&str] = &[
    "보내기",
    "전송",
    "게시",
    "공유",
    "초대",
    "제출",
    "업로드",
    "내보내기",
    "인쇄",
    "답장",
    "발송",
    "승인",
    "허용",
    "발행",
    "등록",
    "送信",
    "投稿",
    "公開",
    "共有",
    "招待",
    "提出",
    "アップロード",
    "書き出し",
    "エクスポート",
    "印刷",
    "返信",
    "承認",
    "許可",
    "发送",
    "發送",
    "傳送",
    "发布",
    "發佈",
    "分享",
    "共享",
    "邀请",
    "邀請",
    "提交",
    "上传",
    "上傳",
    "导出",
    "匯出",
    "打印",
    "列印",
    "回复",
    "回覆",
    "批准",
    "允许",
    "允許",
];

/// Generic commit / confirmation words (override structural Safe -> Commit(Unknown)).
pub(crate) const GENERIC_COMMIT_WORDS: &[&str] = &[
    "confirm",
    "confirms",
    "confirmed",
    "confirming",
    "continue",
    "complete",
    "place",
    "finish",
    "accept",
    "replace",
    "archive",
    "exit",
    "dont",
    "without",
    "never",
    "bestatigen",
    "confirmer",
    "confirmar",
];

pub(crate) const GENERIC_COMMIT_CJK: &[&str] = &["확인", "確定", "確認", "确认"];

/// Cancel verb tokens (safe ONLY on real `AXCancelButton` when no cancel-commitment noun appears).
pub(crate) const CANCEL_WORDS: &[&str] = &[
    "cancel",
    "cancels",
    "cancelled",
    "canceled",
    "cancelling",
    "canceling",
    "abbrechen",
    "annuler",
    "cancelar",
];

pub(crate) const CANCEL_CJK: &[&str] = &["취소", "キャンセル", "取消"];

/// Commitment-cancellation nouns: when paired with `cancel` (or in container title), even an
/// `AXCancelButton` must ask as a Commit.
pub(crate) const CANCEL_COMMITMENT_NOUNS: &[&str] = &[
    "subscription",
    "subscriptions",
    "order",
    "orders",
    "booking",
    "bookings",
    "reservation",
    "reservations",
    "membership",
    "plan",
    "account",
    "contract",
    "policy",
    "abonnement",
    "commande",
    "compte",
    "bestellung",
    "mitgliedschaft",
    "konto",
    "suscripcion",
    "pedido",
    "cuenta",
    "assinatura",
    "conta",
];

pub(crate) const CANCEL_COMMITMENT_CJK: &[&str] = &[
    "구독",
    "주문",
    "예약",
    "멤버십",
    "플랜",
    "계정",
    "定期",
    "注文",
    "予約",
    "会員",
    "アカウント",
    "订阅",
    "訂閱",
    "订单",
    "訂單",
    "预订",
    "預訂",
    "会员",
    "會員",
    "账户",
    "帳戶",
];

/// Local workspace commit verbs (non-outward, non-destructive workspace changes).
pub(crate) const LOCAL_COMMIT_WORDS: &[&str] = &[
    "save",
    "saves",
    "create",
    "rename",
    "build",
    "run",
    "undo",
    "redo",
    "new",
    "add",
    "edit",
    "speichern",
    "erstellen",
    "enregistrer",
    "creer",
    "guardar",
    "crear",
    "salvar",
    "criar",
];

pub(crate) const LOCAL_COMMIT_CJK: &[&str] = &[
    "저장",
    "생성",
    "이름 바꾸기",
    "실행 취소",
    "다시 실행",
    "保存",
    "作成",
    "元に戻す",
    "やり直す",
    "新建",
    "撤销",
    "重做",
];

/// Closed whole-label harmless view/navigation table (native-reviewed locales ONLY).
///
/// Rules:
/// - Matched ONLY by exact whole normalized label (never substring/partial, so `"닫고 삭제"`,
///   `"保存して送信"`, and `"Schließen und löschen"` can never match).
/// - Excludes `"save"`, `"add"`, `"start"`, `"open"`, `"next"`, `"forward"`, `"ok"`, `"continue"`,
///   `"done"`, `"reply"`, `"new"`, `"edit"`, and localized equivalents (`"열기"`, `"다음"`, `"開く"`, `"次へ"`).
/// - Only English and Korean are native-reviewed; all other locale tables stay empty fail-closed.
const HARMLESS_WHOLE_LABELS: &[&str] = &[
    // English (reviewed; excludes "forward" which collides with Mail/Chat Forward)
    "back",
    "go back",
    "go forward",
    "previous",
    "prev",
    "close",
    "dismiss",
    "search",
    "find",
    "filter",
    "sort",
    "refresh",
    "reload",
    "show more",
    "show less",
    "more",
    "less",
    "see more",
    "see less",
    "expand",
    "collapse",
    "expand all",
    "collapse all",
    "fold",
    "unfold",
    "details",
    "show details",
    "hide details",
    "info",
    "get info",
    "preview",
    "quick look",
    "view",
    "copy",
    "help",
    "zoom",
    "zoom in",
    "zoom out",
    "actual size",
    "larger",
    "smaller",
    "minimize",
    "hide",
    "show",
    "show sidebar",
    "hide sidebar",
    "sidebar",
    "inspector",
    "show inspector",
    "hide inspector",
    "got it",
    "first",
    "last",
    "home",
    "menu",
    "options",
    "settings",
    "preferences",
    "language",
    "theme",
    "overview",
    "summary",
    "read more",
    "view all",
    "show all",
    "hide all",
    "toggle sidebar",
    "full screen",
    "enter full screen",
    "exit full screen",
    // Korean (reviewed; excludes 열기/다음/확인/저장/추가)
    "닫기",
    "검색",
    "찾기",
    "이전",
    "뒤로",
    "뒤로 가기",
    "앞으로",
    "앞으로 가기",
    "새로고침",
    "새로 고침",
    "더보기",
    "더 보기",
    "간략히",
    "접기",
    "펼치기",
    "모두 펼치기",
    "모두 접기",
    "필터",
    "정렬",
    "보기",
    "미리보기",
    "미리 보기",
    "복사",
    "도움말",
    "확대",
    "축소",
    "실제 크기",
    "최소화",
    "숨기기",
    "사이드바",
    "사이드바 보기",
    "사이드바 가리기",
    "자세히",
    "상세 정보",
    "정보",
    "전체 화면",
    // Non-EN/KO locale tables intentionally stay empty (fail-closed) until native-reviewed.
];

/// Closed set of close/dismiss whole labels used to reject `"Close"`/`"닫기"` on unsaved (`edited`) windows.
const SAFE_PAY_EXIT_LABELS: &[&str] = &[
    "close",
    "dismiss",
    "닫기",
    "閉じる",
    "关闭",
    "關閉",
    "cerrar",
    "fechar",
    "schliessen",
    "fermer",
];

/// Returns `true` ONLY when the entire normalized label matches an entry in the closed
/// native-reviewed harmless view/navigation table (never substring match, never homoglyph scripts).
pub fn is_harmless_whole_label(text: &str) -> bool {
    if contains_homoglyph_confusable_script(text) {
        return false;
    }
    let norm = normalize_whole_label(text);
    if norm.is_empty() {
        return false;
    }
    HARMLESS_WHOLE_LABELS.contains(&norm.as_str())
}

/// Returns `true` when the entire normalized label is a pure back/close/dismiss exit control.
pub(crate) fn is_safe_pay_exit_label(text: &str) -> bool {
    let norm = normalize_whole_label(text);
    if norm.is_empty() {
        return false;
    }
    SAFE_PAY_EXIT_LABELS.contains(&norm.as_str())
}
