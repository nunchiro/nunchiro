//! Pre-write secret redaction for agent-authored ledger text (`ORCH-1b` Amendment 2, spec §3.1).
//!
//! Replaces raw provider keys, Bearer/Authorization credentials, PEM private key blocks, and
//! high-entropy `api_key`/`token`/`secret`/`password` assignments with `«redacted»` while leaving
//! normal git SHAs, file paths, PR numbers, UUIDs, and ordinary prose untouched.

/// Marker written in place of any stripped secret.
pub const REDACTED: &str = "«redacted»";

const SECRET_KEYS: [&str; 10] = [
    "api_key",
    "apikey",
    "api-key",
    "secret_key",
    "private_key",
    "access_key",
    "token",
    "secret",
    "password",
    "passwd",
];

const AUTH_SCHEMES: [&str; 8] = [
    "bearer",
    "basic",
    "token",
    "apikey",
    "digest",
    "hmac",
    "oauth",
    "aws4-hmac-sha256",
];

const PATH_EXTENSIONS: [&str; 16] = [
    ".rs", ".ts", ".tsx", ".js", ".jsx", ".json", ".toml", ".md", ".py", ".sh", ".txt", ".yml",
    ".yaml", ".env", ".pem", ".key",
];

/// Strips raw secrets from `input`, replacing each detected secret with `«redacted»`.
/// Runs `crate::logs::mask` first so live tokens registered via `crate::logs::register`,
/// `cookie`/`credentials` keys, and short `password`/`token` values are always masked, then
/// applies PEM, assignment/header, and provider-token passes. Idempotent: calling it twice
/// produces the same string.
pub fn redact_secrets(input: &str) -> String {
    let masked = mask_with_logs(input);
    let no_pem = redact_pem_blocks(&masked);
    let no_assign = redact_assignments_and_headers(&no_pem);
    redact_provider_tokens(&no_assign)
}

/// Redacts secrets while line breaks are still intact, collapses whitespace to single spaces,
/// and caps the result to `max_chars` Unicode scalar values.
pub fn sanitize_line(input: &str, max_chars: usize) -> String {
    let redacted = redact_secrets(input);
    let flat = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(max_chars).collect()
}

/// What `first_words` takes out: control characters, every character that is drawn as nothing (Unicode's
/// Default_Ignorable_Code_Point and the annotation marks), and Markdown's `*` and backtick. Wider than the shared
/// `rights::hidden`, which other texts obey.
fn no_word(c: char) -> bool {
    c != '\n' && c.is_control()
        || crate::board::rights::hidden(c)
        || matches!(c, '*' | '`' | '\u{ad}' | '\u{34f}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// The first line with words of an agent's message, at most 200 characters, for a quote: no secret, no `no_word`, no
/// double quote. Masked before each cut (half a secret is not known as one). A removed character can split a secret, and
/// the mask then covers only a part of it: a text with both a removed character and a mask has no words.
pub fn first_words(text: &str) -> Option<String> {
    let whole = match text.char_indices().nth(4096) {
        Some((cut, _)) => &text[..text[..cut].rfind(['\n', '\r'])?],
        None => text,
    };
    let fence = |l: &&str| l.trim().starts_with("```") || l.trim().starts_with("~~~");
    let whole = whole.replace('\r', "\n");
    let whole = whole.lines().filter(|l| !fence(l)).collect::<Vec<_>>();
    let whole = whole.join("\n");
    let shown = whole.replace(no_word, "");
    // `__` is bold as well, but names have it too (`__init__`): out for the check, not for the quote.
    let bare = shown.replace("__", "");
    let clean = redact_secrets(&shown);
    let masked = |t: &str| redact_secrets(t) != t;
    if bare != whole && (clean != shown || masked(&whole) || masked(&bare)) {
        return None;
    }
    let line = clean
        .lines()
        .map(str::trim)
        .map(|l| match l.trim_start_matches('#').strip_prefix(' ') {
            Some(heading) => heading.trim_start(),
            None => l, // "#12" is no heading
        })
        .find(|l| l.contains(char::is_alphanumeric))?;
    if crate::start_secrets::has_url_password(line) {
        return None;
    }
    let line: String = line.chars().take(200).collect();
    let quote = |c: char| "\"\u{201c}\u{201d}\u{201e}\u{201f}\u{ff02}".contains(c);
    Some(line.replace(quote, "'"))
}

/// Redacts embedded userinfo credentials (`scheme://user:pass@host` and known/registered tokens
/// in `scheme://token@host`), secret query/fragment parameters (`?access_token=...`, `?api_key=...`),
/// and raw/registered secrets inside a URL without corrupting normal GitHub/GitLab URLs. Idempotent.
pub fn redact_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return redact_secrets(url);
    };
    let after_scheme = scheme_end + 3;
    let rest = &url[after_scheme..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let tail = &rest[authority_end..];

    let mut out = String::with_capacity(url.len());
    out.push_str(&url[..after_scheme]);
    if let Some(at) = authority.rfind('@') {
        let userinfo = &authority[..at];
        let host = &authority[at + 1..];
        if let Some(colon) = userinfo.find(':') {
            let user = &userinfo[..colon];
            let pass = &userinfo[colon + 1..];
            out.push_str(&redact_secrets(user));
            out.push(':');
            if !pass.is_empty() {
                out.push_str(REDACTED);
            }
        } else {
            out.push_str(&redact_secrets(userinfo));
        }
        out.push('@');
        out.push_str(&redact_secrets(host));
    } else {
        out.push_str(&redact_secrets(authority));
    }
    out.push_str(&redact_url_tail(tail));
    out
}

fn redact_url_tail(tail: &str) -> String {
    let (before_hash, hash) = match tail.find('#') {
        Some(i) => (&tail[..i], Some(&tail[i + 1..])),
        None => (tail, None),
    };
    let mut out = match before_hash.find('?') {
        Some(q) => {
            let path = redact_secrets(&before_hash[..q]);
            let query = before_hash[q + 1..]
                .split('&')
                .map(redact_secrets)
                .collect::<Vec<_>>()
                .join("&");
            format!("{path}?{query}")
        }
        None => redact_secrets(before_hash),
    };
    if let Some(frag) = hash {
        out.push('#');
        let redacted_frag = frag
            .split('&')
            .map(redact_secrets)
            .collect::<Vec<_>>()
            .join("&");
        out.push_str(&redacted_frag);
    }
    out
}

fn mask_with_logs(input: &str) -> String {
    let masked = String::from_utf8_lossy(&crate::logs::mask(input.as_bytes())).into_owned();
    normalize_log_markers(&masked)
}

fn normalize_log_markers(input: &str) -> String {
    const PREFIX: &str = "[redacted:";
    if !input.contains(PREFIX) {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(at) = rest.find(PREFIX) {
        out.push_str(&rest[..at]);
        let after = &rest[at + PREFIX.len()..];
        if let Some(close) = after.find(']') {
            let kind = &after[..close];
            if !kind.is_empty()
                && kind
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                out.push_str(REDACTED);
                rest = &after[close + 1..];
                continue;
            }
        }
        out.push_str(PREFIX);
        rest = after;
    }
    out.push_str(rest);
    out
}

/// True for each text that `redact_pem_blocks` could change because of a private key, and for more: it pairs no markers and
/// reads no lines, so no other text beside a marker can hide it.
pub(super) fn holds_key_marker(text: &str) -> bool {
    text.contains("PRIVATE KEY") && text.contains("-----")
}

/// Replaces PEM/OpenSSH/PGP private key blocks (`-----BEGIN … PRIVATE KEY…-----` to `-----END …-----`,
/// or to end-of-input if truncated, as well as headless `-----END … PRIVATE KEY…-----` tails).
fn redact_pem_blocks(input: &str) -> String {
    let text = redact_headless_pem(input);
    const BEGIN: &str = "-----BEGIN ";
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find(BEGIN) {
        let head_end = rest[at..].find('\n').map_or(rest.len(), |n| at + n);
        if !rest[at..head_end].contains("PRIVATE KEY") {
            out.push_str(&rest[..head_end]);
            rest = &rest[head_end..];
            continue;
        }
        out.push_str(&rest[..at]);
        out.push_str(REDACTED);
        rest = match rest[head_end..].find("-----END ") {
            Some(e) => {
                let end = head_end + e;
                let close = rest[end + 9..]
                    .find("-----")
                    .map_or(rest.len(), |c| end + 9 + c + 5);
                &rest[close..]
            }
            None => "",
        };
    }
    out.push_str(rest);
    out
}

fn redact_headless_pem(text: &str) -> String {
    let Some(end) = text.find("-----END ") else {
        return text.to_string();
    };
    let line_end = text[end..].find('\n').map_or(text.len(), |n| end + n);
    if text[..end].contains("-----BEGIN ") || !text[end..line_end].contains("PRIVATE KEY") {
        return text.to_string();
    }
    let mut start = end;
    for line in text[..end].split_inclusive('\n').rev() {
        let body = line.trim_end_matches(['\n', '\r']);
        if body.is_empty() || body.contains(char::is_whitespace) {
            break;
        }
        start -= line.len();
    }
    format!("{}{REDACTED}{}", &text[..start], &text[line_end..])
}

/// Redacts `Bearer <token>`, `Authorization: …`, and high-entropy `key=value` / `key: value`
/// credential assignments.
fn redact_assignments_and_headers(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut word_start = true;
    while i < bytes.len() {
        if word_start && is_key_byte(bytes[i]) {
            if let Some((prefix_end, val_end)) = match_bearer(input, i) {
                out.push_str(&input[i..prefix_end]);
                out.push_str(REDACTED);
                i = val_end;
                word_start = false;
                continue;
            }
            if let Some((prefix_end, val_end)) = match_authorization_header(input, i) {
                out.push_str(&input[i..prefix_end]);
                out.push_str(REDACTED);
                i = val_end;
                word_start = false;
                continue;
            }
            if let Some((prefix_end, val_end)) = match_secret_assignment(input, i) {
                out.push_str(&input[i..prefix_end]);
                out.push_str(REDACTED);
                i = val_end;
                word_start = false;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        word_start = !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'));
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn match_bearer(input: &str, i: usize) -> Option<(usize, usize)> {
    let rest = &input[i..];
    if rest.len() < 7 || !rest.as_bytes()[..6].eq_ignore_ascii_case(b"bearer") {
        return None;
    }
    let after_kw = i + 6;
    if !matches!(input.as_bytes().get(after_kw), Some(b' ' | b'\t')) {
        return None;
    }
    let val_start = skip_hws(input.as_bytes(), after_kw);
    let val_end = scan_token_end(input, val_start, None);
    let val = &input[val_start..val_end];
    if val == REDACTED || val.len() < 8 {
        return None;
    }
    Some((val_start, val_end))
}

fn match_authorization_header(input: &str, i: usize) -> Option<(usize, usize)> {
    let bytes = input.as_bytes();
    let end = i + bytes[i..].iter().take_while(|&&b| is_key_byte(b)).count();
    let key = &input[i..end];
    if !key_matches_suffix(key, "authorization") {
        return None;
    }
    let mut j = skip_hws_and_quotes(bytes, end);
    if !matches!(bytes.get(j), Some(b':' | b'=')) {
        return None;
    }
    j = skip_hws(bytes, j + 1);
    let quote = bytes.get(j).copied().filter(|&b| b == b'"' || b == b'\'');
    if quote.is_some() {
        j += 1;
    }
    let first_end = scan_token_end(input, j, None);
    let first = &input[j..first_end];
    if AUTH_SCHEMES.iter().any(|s| first.eq_ignore_ascii_case(s))
        && matches!(bytes.get(first_end), Some(b' ' | b'\t'))
    {
        let val_start = skip_hws(bytes, first_end);
        let val_end = scan_token_end(input, val_start, quote);
        let val = &input[val_start..val_end];
        if val != REDACTED && val.len() >= 8 {
            return Some((val_start, val_end));
        }
        return None;
    }
    let val_end = scan_token_end(input, j, quote);
    let val_end = if quote.is_none() {
        trim_trailing_dots(input, j, val_end)
    } else {
        val_end
    };
    let val = &input[j..val_end];
    if val != REDACTED && (is_provider_token(val) || is_high_entropy_secret(val, false)) {
        return Some((j, val_end));
    }
    None
}

fn match_secret_assignment(input: &str, i: usize) -> Option<(usize, usize)> {
    let bytes = input.as_bytes();
    let end = i + bytes[i..].iter().take_while(|&&b| is_key_byte(b)).count();
    let key = &input[i..end];
    let matched_key = SECRET_KEYS
        .iter()
        .copied()
        .find(|suffix| key_matches_suffix(key, suffix))?;
    let is_password = matches!(matched_key, "password" | "passwd");
    let mut j = skip_hws_and_quotes(bytes, end);
    if !matches!(bytes.get(j), Some(b'=' | b':')) {
        return None;
    }
    j = skip_hws(bytes, j + 1);
    j = skip_single_eol(bytes, j);
    let quote = bytes.get(j).copied().filter(|&b| b == b'"' || b == b'\'');
    if quote.is_some() {
        j += 1;
    }
    let val_end = scan_token_end(input, j, quote);
    let val_end = if quote.is_none() {
        trim_trailing_dots(input, j, val_end)
    } else {
        val_end
    };
    let val = &input[j..val_end];
    if val.is_empty() || val == REDACTED {
        return None;
    }
    if is_provider_token(val) || is_high_entropy_secret(val, is_password) {
        Some((j, val_end))
    } else {
        None
    }
}

/// Scans standalone token words for known provider prefixes and JWTs.
fn redact_provider_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if !is_token_word_byte(bytes[i]) {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let end = i + bytes[i..]
            .iter()
            .take_while(|&&b| is_token_word_byte(b))
            .count();
        let word = &input[i..end];
        let trimmed = word.trim_end_matches('.');
        if is_provider_token(trimmed) {
            out.push_str(REDACTED);
            out.push_str(&word[trimmed.len()..]);
        } else {
            out.push_str(word);
        }
        i = end;
    }
    out
}

/// Returns true if `word` matches a known provider API key, token, or JWT shape.
fn is_provider_token(word: &str) -> bool {
    let b = word.as_bytes();
    let tail = |prefix: &[u8], min: usize, ok: fn(u8) -> bool| {
        b.starts_with(prefix)
            && b.len() >= prefix.len() + min
            && b[prefix.len()..].iter().all(|&c| ok(c))
    };
    let alnum_dash = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-');
    let alnum_under = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let aws_char = |c: u8| c.is_ascii_uppercase() || c.is_ascii_digit();

    tail(b"sk-ant-", 10, alnum_dash)
        || tail(b"sk-proj-", 10, alnum_dash)
        || tail(b"sk-svcacct-", 10, alnum_dash)
        || tail(b"sk-admin-", 10, alnum_dash)
        || tail(b"sk-", 20, alnum_dash)
        || [b"ghp_", b"gho_", b"ghu_", b"ghs_", b"ghr_"]
            .iter()
            .any(|p| tail(*p, 20, alnum_under))
        || tail(b"github_pat_", 20, alnum_under)
        || [b"xoxb-", b"xoxa-", b"xoxp-", b"xoxr-", b"xoxs-"]
            .iter()
            .any(|p| tail(*p, 10, alnum_dash))
        || ((b.starts_with(b"AKIA") || b.starts_with(b"ASIA"))
            && b.len() >= 20
            && b[4..].iter().all(|&c| aws_char(c)))
        || tail(b"AIza", 30, alnum_dash)
        || [b"sk_live_", b"rk_live_"]
            .iter()
            .any(|p| tail(*p, 16, alnum_under))
        || is_jwt(word)
}

fn is_jwt(word: &str) -> bool {
    word.starts_with("eyJ")
        && word.split('.').count() == 3
        && word.split('.').all(|part| {
            part.len() >= 4
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
}

/// Heuristic for values assigned to generic secret keys (`api_key=`, `token=`, `secret=`, `password=`).
/// Rejects UUIDs, file paths, placeholders, and low-entropy prose/identifiers.
fn is_high_entropy_secret(val: &str, is_password: bool) -> bool {
    if val.len() < 8
        || is_uuid(val)
        || looks_like_file_path(val)
        || is_placeholder(val)
        || val.contains(char::is_whitespace)
    {
        return false;
    }
    let has_lower = val.bytes().any(|b| b.is_ascii_lowercase());
    let has_upper = val.bytes().any(|b| b.is_ascii_uppercase());
    let has_digit = val.bytes().any(|b| b.is_ascii_digit());
    let has_symbol = val
        .bytes()
        .any(|b| b.is_ascii_punctuation() || !b.is_ascii());
    let classes = has_lower as u8 + has_upper as u8 + has_digit as u8 + has_symbol as u8;
    let entropy = shannon_entropy(val);

    if is_password {
        (val.len() >= 12 && entropy >= 2.8 && (classes >= 2 || val.len() >= 16))
            || (val.len() >= 8 && classes >= 3 && entropy >= 2.6)
    } else {
        (val.len() >= 12 && (has_digit || (has_upper && has_lower)) && entropy >= 3.0)
            || (val.len() >= 8 && classes >= 3 && entropy >= 2.8)
            || (val.len() >= 32 && entropy >= 3.6)
    }
}

fn shannon_entropy(s: &str) -> f64 {
    let mut counts = [0u32; 256];
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return 0.0;
    }
    for &b in bytes {
        counts[b as usize] += 1;
    }
    let len = bytes.len() as f64;
    counts
        .iter()
        .filter(|&&c| c > 0)
        .map(|&c| {
            let p = c as f64 / len;
            -p * p.log2()
        })
        .sum()
}

pub(crate) fn is_uuid(val: &str) -> bool {
    let b = val.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (idx, &ch) in b.iter().enumerate() {
        let hyphen = matches!(idx, 8 | 13 | 18 | 23);
        if hyphen {
            if ch != b'-' {
                return false;
            }
        } else if !ch.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn looks_like_file_path(val: &str) -> bool {
    if val.starts_with('/')
        || val.starts_with("./")
        || val.starts_with("../")
        || val.starts_with("~/")
    {
        return true;
    }
    if val.contains('/') {
        let lower = val.to_ascii_lowercase();
        if PATH_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
            return true;
        }
        // Multi-segment lowercase path like `crates/nunchiro-core/src/ledger`
        let segs: Vec<&str> = val.split('/').collect();
        if segs.len() >= 2
            && segs.iter().all(|s| {
                !s.is_empty()
                    && s.bytes().all(|b| {
                        b.is_ascii_lowercase()
                            || b.is_ascii_digit()
                            || matches!(b, b'_' | b'-' | b'.')
                    })
            })
        {
            return true;
        }
    }
    false
}

fn is_placeholder(val: &str) -> bool {
    let lower = val.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "redacted" | "null" | "none" | "true" | "false" | "empty" | "unset" | "changeme"
    ) {
        return true;
    }
    if (val.starts_with('<') && val.ends_with('>'))
        || val.starts_with("${")
        || val.starts_with('$')
        || (val.starts_with('[') && val.ends_with(']'))
        || lower.starts_with("your_")
        || lower.starts_with("your-")
        || lower.starts_with("example_")
        || lower.starts_with("example-")
        || lower.starts_with("replace_")
        || lower.starts_with("placeholder")
    {
        return true;
    }
    let first = val.as_bytes()[0];
    val.bytes().all(|b| b == first)
}

fn key_matches_suffix(key: &str, suffix: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    if lower == suffix {
        return true;
    }
    lower
        .strip_suffix(suffix)
        .is_some_and(|prefix| prefix.ends_with('_') || prefix.ends_with('-'))
}

fn is_key_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn is_token_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

fn skip_hws(bytes: &[u8], mut j: usize) -> usize {
    while matches!(bytes.get(j), Some(b' ' | b'\t')) {
        j += 1;
    }
    j
}

fn skip_hws_and_quotes(bytes: &[u8], mut j: usize) -> usize {
    while matches!(bytes.get(j), Some(b' ' | b'\t' | b'"' | b'\'')) {
        j += 1;
    }
    j
}

fn skip_single_eol(bytes: &[u8], j: usize) -> usize {
    let eol = match &bytes[j.min(bytes.len())..] {
        [b'\r', b'\n', ..] | [b'\\', b'\n', ..] => 2,
        [b'\\', b'\r', b'\n', ..] => 3,
        [b'\n', ..] => 1,
        _ => 0,
    };
    if eol > 0 { skip_hws(bytes, j + eol) } else { j }
}

fn trim_trailing_dots(input: &str, start: usize, mut end: usize) -> usize {
    let bytes = input.as_bytes();
    while end > start && bytes[end - 1] == b'.' {
        end -= 1;
    }
    end
}

fn scan_token_end(input: &str, start: usize, quote: Option<u8>) -> usize {
    let bytes = input.as_bytes();
    let mut end = start;
    while end < bytes.len() {
        let b = bytes[end];
        let stop = match quote {
            Some(q) => {
                (b == q && (end == start || bytes[end - 1] != b'\\')) || b == b'\n' || b == b'\r'
            }
            None => b.is_ascii_whitespace() || b",;&)]}\"'<>".contains(&b),
        };
        if stop {
            break;
        }
        end += 1;
    }
    end
}
