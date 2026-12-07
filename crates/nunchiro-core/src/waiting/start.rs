//! Claude and Codex start questions drawn as unnumbered rows (folder trust, `--add-dir`, external imports).

/// Claude's unnumbered "No" option rows in start questions: folder trust ("No, exit") and Claude 2.1.337's `--add-dir`
/// question ("No, start without it").
pub(super) const START_NO: [&str; 3] = [
    "No, exit",
    "No, start without it",
    "No, disable external imports",
];
/// The unnumbered rows of the start questions: Claude's (`start_rows`), and Codex's trust list without numbers.
pub(super) const START_LABELS: [&str; 5] = [
    crate::queue::TRUST_YES,
    "Yes, add it",
    "Yes, allow external imports",
    "Trust and continue",
    "Quit",
];
/// w25-s: a start question's own option rows ("No, exit" and its Yes row), each a whole row: a narrow window wraps the
/// question past the terminal's rows and its heading scrolls off the top, while these rows stay at the bottom.
pub(super) fn start_rows(text: &str) -> bool {
    let rows: Vec<&str> = text
        .lines()
        .map(|l| {
            l.trim_start_matches(|c: char| !c.is_alphanumeric())
                .trim_end()
        })
        .collect();
    rows.iter().any(|r| START_NO.contains(r))
        && rows
            .iter()
            .any(|r| r.starts_with("Yes, ") && START_LABELS.contains(r))
}
