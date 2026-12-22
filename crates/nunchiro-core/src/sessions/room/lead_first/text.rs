//! Foreign words: every line is marked, so none reads as the core's.
use super::Ask;

pub(super) fn quote(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(|line| format!("> {line}")).collect();
    lines.join("\n")
}
pub(super) fn flat(text: &str) -> String {
    crate::sessions::wake::one_line(&Ask::clean(text)).replace('"', "")
}
pub(super) fn unquote(body: &str) -> String {
    let lines: Vec<&str> = (body.lines())
        .filter_map(|l| l.strip_prefix("> "))
        .collect();
    lines.join("\n")
}
fn numbered(line: &str) -> Option<(usize, &str)> {
    let (n, label) = line.strip_prefix("  ")?.split_once(". ")?;
    Some((n.parse().ok()?, label))
}
pub(super) fn options(text: &str) -> Vec<String> {
    let listed: Vec<_> = text.lines().filter_map(numbered).collect();
    let in_order = listed.iter().zip(1..).all(|((n, _), at)| *n == at);
    let labels = listed.into_iter().map(|(_, label)| label.to_string());
    labels.filter(|_| in_order).collect()
}
pub(super) fn asked(text: &str) -> String {
    let words: Vec<&str> = (text.lines())
        .take_while(|l| numbered(l).is_none())
        .collect();
    serde_json::json!({"question": words.join("\n")}).to_string()
}
