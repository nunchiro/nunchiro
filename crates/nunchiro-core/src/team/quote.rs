//! A file's or a text's words for a brief: control characters dropped, secrets masked, cut at a byte limit.
use super::*;

/// A file's text for a brief: missing or unreadable reads as empty, a long one is cut at a character boundary.
pub(super) fn quote(path: &Path) -> String {
    quote_cut(
        path,
        "[cut here: the file is longer, over the 6 KB a brief quotes; read it for the rest, and tidy it when the user asks]",
    )
}

/// A file's text for a brief: missing or unreadable reads as empty, a long one is cut at a character boundary, with
/// `cut` as the line where it is cut.
pub(super) fn quote_cut(path: &Path, cut: &str) -> String {
    let text = store::read_regular(path)
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    quote_text(text, MEMORY_QUOTE_MAX, cut)
}

/// A text for a brief, cut at `max` bytes at a character boundary, `cut` the line where it is cut.
pub(super) fn quote_text(mut text: String, max: usize, cut: &str) -> String {
    // Q9 ja-J6-1: a CR (CRLF file), ESC or form feed would make the brief's send fail (`delivery::check_text`).
    text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    // Ticket 1005: masked here too, so no brief quotes a secret whoever asked for it (`check_memory` writes it back).
    let text = mask_secrets(&text).0;
    if text.len() <= max {
        return text.trim().to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n{cut}", text[..end].trim())
}
