//! Strict schema, text, key, and link validation for built-in pages.
use super::{DATA_MAX_BYTES, ID_MAX, ITEMS_MAX, PageData, PageItem, TEXT_MAX_CHARS};
use crate::board::rights::hidden;
use std::collections::HashSet;

/// Safe page key: lowercase ASCII letters, digits, single hyphens, 1..=40 chars.
pub fn valid_page_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= ID_MAX
        && !id.starts_with('-')
        && !id.ends_with('-')
        && !id.contains("--")
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Validates a page ID and returns a clear error if invalid.
pub fn check_page_id(id: &str) -> Result<(), String> {
    if !valid_page_id(id) {
        return Err(format!(
            "page id {id:?} must be 1 to {ID_MAX} lowercase letters, digits, or single hyphens"
        ));
    }
    Ok(())
}

/// Validates plain text: length <= `TEXT_MAX_CHARS`, no control chars other than `\n`/`\t`,
/// and no bidi override or hidden Unicode characters.
pub fn check_plain_text(field: &str, text: &str, allow_empty: bool) -> Result<(), String> {
    if !allow_empty && text.trim().is_empty() {
        return Err(format!("page {field} cannot be empty"));
    }
    if text.chars().count() > TEXT_MAX_CHARS {
        return Err(format!(
            "page {field} exceeds length limit ({TEXT_MAX_CHARS} chars)"
        ));
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(format!(
            "page {field} contains disallowed control characters"
        ));
    }
    if text.chars().any(hidden) {
        return Err(format!(
            "page {field} contains disallowed bidi or hidden characters"
        ));
    }
    Ok(())
}

/// Validates a single-line plain field (no control chars at all, including newline/tab, no bidi/hidden).
pub fn check_single_line(field: &str, text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err(format!("page {field} cannot be empty"));
    }
    if text.chars().count() > TEXT_MAX_CHARS {
        return Err(format!(
            "page {field} exceeds length limit ({TEXT_MAX_CHARS} chars)"
        ));
    }
    if text.chars().any(char::is_control) {
        return Err(format!(
            "page {field} contains disallowed control characters"
        ));
    }
    if text.chars().any(hidden) {
        return Err(format!(
            "page {field} contains disallowed bidi or hidden characters"
        ));
    }
    Ok(())
}

fn valid_loop_id(id: &str) -> bool {
    id.strip_prefix('L').is_some_and(|rest| {
        !rest.is_empty() && rest.len() <= 16 && rest.bytes().all(|b| b.is_ascii_digit())
    })
}

fn valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
    }
    true
}

fn check_https_url(raw: &str) -> Result<(), String> {
    let rest = raw
        .strip_prefix("https://")
        .ok_or_else(|| "ref URL must use https://".to_string())?;
    if raw
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || hidden(c))
    {
        return Err("ref URL must not contain whitespace or control characters".into());
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() {
        return Err("ref https:// URL must include a host".into());
    }
    if authority.contains('@') {
        return Err("ref https:// URL must not include credentials".into());
    }
    if authority.contains('\\') {
        return Err("ref https:// URL contains an invalid host".into());
    }
    let host = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((addr, tail)) = after_open.split_once(']') else {
            return Err("ref https:// URL has an invalid IPv6 host".into());
        };
        if addr.is_empty()
            || !addr
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        {
            return Err("ref https:// URL has an invalid IPv6 host".into());
        }
        if !tail.is_empty() {
            let port_str = tail
                .strip_prefix(':')
                .ok_or_else(|| "ref https:// URL has an invalid port".to_string())?;
            let port: u16 = port_str
                .parse()
                .ok()
                .filter(|&p| p > 0)
                .ok_or_else(|| "ref https:// URL has an invalid port".to_string())?;
            let _ = port;
        }
        return Ok(());
    } else if let Some((h, port_str)) = authority.rsplit_once(':') {
        let port: u16 = port_str
            .parse()
            .ok()
            .filter(|&p| p > 0)
            .ok_or_else(|| "ref https:// URL has an invalid port".to_string())?;
        let _ = port;
        h
    } else {
        authority
    };
    if !valid_hostname(host) {
        return Err("ref https:// URL has an invalid host".into());
    }
    Ok(())
}

/// Validates a page item `ref`: only `https://...` (valid host, no credentials),
/// `item:<id>`, `card:<id>`, or `loop:<id>`.
pub fn check_ref(raw: &str) -> Result<(), String> {
    check_single_line("ref", raw)?;
    if raw.starts_with("https://") {
        return check_https_url(raw);
    }
    if let Some(id) = raw.strip_prefix("item:") {
        if crate::store::valid_id(id) {
            return Ok(());
        }
        return Err(format!("ref item:{id} has an invalid item id"));
    }
    if let Some(id) = raw.strip_prefix("card:") {
        if crate::store::valid_id(id) {
            return Ok(());
        }
        return Err(format!("ref card:{id} has an invalid card id"));
    }
    if let Some(id) = raw.strip_prefix("loop:") {
        if valid_loop_id(id) {
            return Ok(());
        }
        return Err(format!("ref loop:{id} has an invalid loop id"));
    }
    Err(format!(
        "ref {raw:?} is not allowed; expected https://..., item:<id>, card:<id>, or loop:<id>"
    ))
}

fn check_item(item: &PageItem, seen_keys: &mut HashSet<String>) -> Result<(), String> {
    check_single_line("item key", &item.key)?;
    if !seen_keys.insert(item.key.clone()) {
        return Err(format!("duplicate item key {:?}", item.key));
    }
    check_plain_text("item title", &item.title, false)?;
    if let Some(text) = &item.text {
        check_plain_text("item text", text, true)?;
    }
    if let Some(amount) = &item.amount {
        check_plain_text("item amount", amount, true)?;
    }
    if let Some(reference) = &item.reference {
        check_ref(reference)?;
    }
    Ok(())
}

/// Parses raw JSON data with `deny_unknown_fields`, checks size/count/text/key/ref rules,
/// and returns the validated `PageData` along with its canonical UTF-8 JSON bytes.
pub fn parse_and_validate(raw_data: &serde_json::Value) -> Result<(PageData, Vec<u8>), String> {
    let raw_bytes = serde_json::to_vec(raw_data).map_err(|e| format!("page data: {e}"))?;
    if raw_bytes.len() > DATA_MAX_BYTES {
        return Err(format!(
            "page data exceeds size limit ({DATA_MAX_BYTES} bytes)"
        ));
    }
    let data: PageData =
        serde_json::from_value(raw_data.clone()).map_err(|e| format!("page data: {e}"))?;
    if let Some(summary) = &data.summary {
        check_plain_text("summary", summary, true)?;
    }
    if data.items.len() > ITEMS_MAX {
        return Err(format!("page data exceeds item limit ({ITEMS_MAX} items)"));
    }
    let mut seen_keys = HashSet::with_capacity(data.items.len());
    for item in &data.items {
        check_item(item, &mut seen_keys)?;
    }
    let stored_bytes = serde_json::to_vec_pretty(&data).map_err(|e| format!("page data: {e}"))?;
    if stored_bytes.len() > DATA_MAX_BYTES {
        return Err(format!(
            "page data exceeds size limit ({DATA_MAX_BYTES} bytes)"
        ));
    }
    Ok((data, stored_bytes))
}
