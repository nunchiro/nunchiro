//! Reading an agent's terminal screen: the input box, dialogs, decisions and the permission footer.
use super::*;

fn prompt_row(rows: &[&str], kind: AgentKind) -> Option<usize> {
    rows.iter().rposition(|r| match kind {
        AgentKind::Codex => r.starts_with('›'),
        AgentKind::Claude => r.starts_with(['❯', '>']),
        _ => r.starts_with('❯'),
    })
}

/// v1a-24: the text in the agent's input box, or `None` when the screen does not show one. Claude 2.1.310 frames
/// its `❯` row (column 0) with full-width `─` rules, any wrapped or further lines indented between them; Codex
/// 0.161.0 draws `›` (column 0), indented lines, one blank row, then one or two indented footer rows to the end of
/// the screen, the first `<model> <effort> · <cwd>`. v1a-24 r2: a box with a choice under it (a row led by a
/// cursor or radio mark at any indent, a numbered option, both as `waiting::screen::choice_row` reads them; a
/// detected decision) or a mark row inside it is `None`: a dialog may be up. A Codex `›` row or line reading as a
/// numbered option is a menu. Known limits: a highlight-only cursor (no mark, number or phrase) or an unknown mark
/// (`▸`) is not seen, rows above the box are not read (a stale dialog in the transcript would block every
/// Enter), and a dialog drawn more than `SWITCH_SETTLE` after its box, with no output between, meets a settled box. The text is the mark row's (a paste shows its start
/// there); empty-box placeholders count as empty: Claude `Try "…"`, Codex "Ask Codex to do anything" and "Ask a
/// follow-up question".
pub(super) fn composer(screen: &str, kind: AgentKind) -> Option<String> {
    read_box(screen, kind, None)
}

pub(super) fn read_box(screen: &str, kind: AgentKind, echo: Option<&str>) -> Option<String> {
    let rows: Vec<&str> = screen.trim_end().lines().collect();
    let codex = kind == AgentKind::Codex;
    let at = prompt_row(&rows, kind)?;
    let mark = rows[at].chars().next()?;
    let below = &rows[at + 1..];
    // v1a-24 r3: the same marks and option rows `detect` reads as choices.
    let cursor = |r: &&str| r.trim_start().starts_with(waiting::screen::CHOICE_MARKS);
    let numbered = |r: &&str| waiting::screen::choice_row(r).is_some();
    let choice =
        |rows: &[&str]| rows.iter().any(|r| cursor(r) || numbered(r)) || decision(rows).is_some();
    // Ticket 1121: under the box, a usage ring row (`○ 6%`, `● 100%`: the mark, then a number with `%`) is no
    // choice; read as one, no box showed, every Enter was dropped and the next paste glued behind the last copy. Any
    // other marked row (`● Continue`) is a choice, as before.
    let ring = |r: &&str| {
        r.trim_start()
            .strip_prefix(['○', '●'])
            .map(str::trim_start)
            .is_some_and(|t| t.starts_with(|c: char| c.is_ascii_digit()) && t.contains('%'))
    };
    let footer_choice = |rows: &[&str]| {
        rows.iter().any(|r| cursor(r) && !ring(r) || numbered(r)) || decision(rows).is_some()
    };
    // The footer's own words, as Claude draws them in every permission mode.
    let footer_words = |r: &&str| {
        [
            "(shift+tab to cycle)",
            "? for shortcuts",
            "esc to interrupt",
        ]
        .iter()
        .any(|w| r.contains(w))
    };
    let rule = |r: &&str| !r.is_empty() && r.chars().all(|c| c == '─');
    // Look 11-17 v11 N11-S2-2: Claude 2.1.327 writes a named session's name (a resumed one has one) into the rule over
    // the box (`──── add-plan-txt-file ─`); the rule under it stays plain. Read as no box, a Stop never ended the turn.
    let top = |r: &str, bottom: &str| r == bottom || r.starts_with("──") && r.ends_with(" ─");
    let boxed = if codex {
        // The composer's shape, as the dialog reader takes it (`waiting::screen::codex_box`).
        waiting::screen::codex_box(&rows, at).is_some_and(|(inner, _)| {
            let body = &below[..inner];
            let footer = &below[inner + 1..];
            !body.iter().any(cursor)
                && (!body.iter().any(numbered)
                    || numbered_echo(rows[at], body, footer, echo).is_some()
                        && !dialog_up(screen, kind))
                && decision(body).is_none()
                && !choice(footer)
        })
    } else {
        let inner = below
            .iter()
            .take_while(|r| r.starts_with("  ") || r.is_empty())
            .count();
        // Ticket 1121: a real 2.1.331 seat's screen as the core read it kept the top rule and the `❯` row but lost the
        // bottom rule (blank rows, then footer pieces: `◔ 30%  2  8`, `(shift+tab to cycle) · ← 2 agents`). With
        // the rule right above, an unnumbered row, nothing under it but indented or blank rows that hold no option, and
        // Claude's footer words among them, it is the box: read as none, every Enter there was dropped.
        let lost = at > 0
            && below.get(inner).is_none()
            && (rule(&rows[at - 1])
                || rows[at - 1].starts_with("──") && rows[at - 1].ends_with(" ─"))
            && !numbered(&rows[at])
            && below.iter().any(footer_words)
            && !footer_choice(below);
        at > 0
            && (mark != '>' || waiting::screen::vim_box(screen))
            && (below
                .get(inner)
                .is_some_and(|r| rule(r) && top(rows[at - 1], r))
                || lost)
            // With the rule lost the rows under the `❯` row are the footer: a ring there (`○ 6%`) is no cursor.
            && !below[..inner].iter().any(|r| cursor(r) && !(lost && ring(r)))
            && !footer_choice(below.get(inner + 1..).unwrap_or_default())
    };
    if !boxed {
        return None;
    }
    let line = rows[at][mark.len_utf8()..].trim();
    let placeholder = match kind {
        AgentKind::Codex => {
            ["Ask Codex to do anything", "Ask a follow-up question"].contains(&line)
        }
        _ => line.starts_with("Try \"") && line.ends_with('"'),
    };
    Some(if placeholder { "" } else { line }.into())
}

/// Only unmarked continuation rows of the pending paste. A wrap consumes no newline.
fn numbered_echo(prompt: &str, body: &[&str], footer: &[&str], echo: Option<&str>) -> Option<()> {
    let mut lines = echo?.split('\n').map(str::trim_end);
    let first = prompt.strip_prefix("› ")?;
    let mut rest = lines.next()?.strip_prefix(first)?.trim_start();
    for row in body {
        let line = if rest.is_empty() { lines.next()? } else { rest };
        if row.is_empty() && !line.is_empty() {
            return None;
        }
        let text = row.strip_prefix("  ").unwrap_or(row);
        rest = line.strip_prefix(text)?.trim_start();
    }
    let model = footer[0].contains(" · /") || footer[0].contains(" · ~");
    let hints = footer.join(" ").to_lowercase();
    let dialog = hints.split_whitespace().any(|w| w == "enter" || w == "esc");
    (!dialog && (model || footer[0].trim() == "? for shortcuts")).then_some(())
}

/// The screen shows the agent's whole input box: also the rule under Claude's, which `composer` can do without.
pub(super) fn whole_box(screen: &str, kind: AgentKind) -> bool {
    let rows: Vec<&str> = screen.trim_end().lines().collect();
    let rule = |r: &&str| !r.is_empty() && r.chars().all(|c| c == '─');
    composer(screen, kind).is_some()
        && (kind != AgentKind::Claude
            || prompt_row(&rows, kind).is_some_and(|at| rows[at + 1..].iter().any(rule)))
}

/// N1: every row of the text in the agent's input box, joined by spaces; `None` when `composer` reads no box.
pub(super) fn box_text(screen: &str, kind: AgentKind) -> Option<String> {
    let first = composer(screen, kind)?;
    let codex = kind == AgentKind::Codex;
    let rows: Vec<&str> = screen.trim_end().lines().collect();
    let at = prompt_row(&rows, kind)?;
    let more: Vec<&str> = if codex {
        let (inner, _) = waiting::screen::codex_box(&rows, at)?;
        rows[at + 1..at + 1 + inner].to_vec()
    } else {
        rows[at + 1..]
            .iter()
            .copied()
            .take_while(|r| r.is_empty() || !r.chars().all(|c| c == '\u{2500}'))
            .collect()
    };
    Some(
        std::iter::once(first.as_str())
            .chain(more.into_iter().map(str::trim))
            .collect::<Vec<_>>()
            .join(" "),
    )
}
/// N1: the box shows exactly the sent words (wrapped as the agent likes), or the placeholder of exactly that paste.
pub(super) fn same_words(shown: &str, sent: &str) -> bool {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown = words(shown);
    shown == words(sent)
        || (shown.starts_with("[Pasted ") || shown.starts_with("[Image #"))
            && holds_paste(&shown, sent)
}

/// The rows of text in Claude's input box (0 when it shows none or only its placeholder): from its `❯` row down to the
/// rule under it.
pub(super) fn box_rows(screen: &str) -> usize {
    if composer(screen, AgentKind::Claude).is_none_or(|t| t.is_empty()) {
        return 0;
    }
    let rows: Vec<&str> = screen.trim_end().lines().collect();
    let Some(at) = prompt_row(&rows, AgentKind::Claude) else {
        return 0;
    };
    rows[at..]
        .iter()
        .take_while(|r| r.is_empty() || !r.chars().all(|c| c == '\u{2500}'))
        .count()
}

/// Look 11-17 N0: after an interrupt key, Claude is back at its input box and its footer no longer offers "esc to
/// interrupt" (the working footer of 2.1.326): the interrupted turn is over.
pub(super) fn interrupted_at_prompt(screen: &str) -> bool {
    composer(screen, AgentKind::Claude).is_some() && !screen.contains("esc to interrupt")
}

/// Ticket 991 (B1, C1): a dialog the queue may not know (Claude's "Switch model?", a trust question just drawn) is
/// on the screen: no input box, and in the last rows an indented cursor row, a marked numbered option, or a decision
/// the detector reads. A send typed now goes into the dialog and its Enter answers it, so it waits.
pub(super) fn dialog_up(screen: &str, kind: AgentKind) -> bool {
    if !matches!(kind, AgentKind::Claude | AgentKind::Codex) || composer(screen, kind).is_some() {
        return false;
    }
    let rows: Vec<&str> = screen.trim_end().lines().collect();
    let tail = &rows[rows.len().saturating_sub(12)..];
    tail.iter().any(|r| {
        waiting::screen::choice_row(r).is_some_and(|(_, _, marked)| marked)
            || r.starts_with(' ') && r.trim_start().starts_with(['❯', '›'])
    }) || decision(tail).is_some()
}

/// v1a-24: the decision (permission, question or dialog) `lines` show, as Claude's detection reads it. A
/// background line ("1 shell still running") is none, and it does not hide one beside it: the lines are read
/// again without it.
fn decision(lines: &[&str]) -> Option<waiting::screen::Detection> {
    let detect = |lines: &[&str]| {
        let mut part = waiting::screen::Screen::new(500, lines.len().max(1)); // wider than any observer row
        part.feed(lines.join("\r\n").as_bytes());
        part.started = true.into(); // a picker or a box was up: this session is past its start dialogs
        part.detect(AgentKind::Claude).filter(|d| {
            matches!(
                d.kind,
                queue::Kind::Permission | queue::Kind::Question | queue::Kind::Dialog
            )
        })
    };
    detect(lines).or_else(|| {
        let rest: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|l| {
                let l = l.to_lowercase();
                !l.contains("shell still running") && !l.contains("shells still running")
            })
            .collect();
        (rest.len() < lines.len()).then(|| detect(&rest)).flatten()
    })
}

/// v1a-20: the composer row holds the paste when, whitespace collapsed and a `…` elision mark trimmed, it is the
/// start of the paste (truncated or wrapped). v1a-24: the agents echo a paste's start, never its end, so a row
/// matching only the end (`Continue` for a prompt ending so) is a menu cursor.
/// v1a-20 r2: Claude 2.1.310 collapses a paste over 800 UTF-16 units or `max(0, min(rows - 10, 2))` newlines into
/// `[Pasted text #N]` (no newline) or `[Pasted text #N +L lines]` (L = its newlines); that exact row holds it. Any
/// newline counts as collapsible, since a short terminal collapses even one.
/// v1a-24: Codex 0.161.0 collapses a paste over 1000 chars into `[Pasted Content C chars]` (C = its chars,
/// newlines included); that exact row holds it.
pub(super) fn holds_paste(row: &str, paste: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(chars) = row
        .strip_prefix("[Pasted Content ")
        .and_then(|r| r.strip_suffix(" chars]"))
    {
        return digits(chars) && chars.parse() == Ok(paste.chars().count());
    }
    if let Some(rest) = row
        .strip_prefix("[Pasted text #")
        .and_then(|r| r.strip_suffix(']'))
    {
        let lines = paste.matches('\n').count();
        return match rest.split_once(" +") {
            None => digits(rest) && lines == 0 && paste.encode_utf16().count() > 800,
            Some((n, count)) => {
                digits(n)
                    && lines > 0
                    && count
                        .strip_suffix(" lines")
                        // Claude writes one newline as "+1 line" (singular).
                        .or_else(|| (count == "1 line").then_some("1"))
                        .is_some_and(|c| digits(c) && c.parse() == Ok(lines))
            }
        };
    }
    // Ticket 1087: a paste that is one image path and nothing else (the composer's image-only message) is drawn as
    // "[Image #N]" by Claude 2.1.330 and Codex 0.161; text with a path, or two paths, stays as typed. Unknown here, the
    // Enter was dropped and the message sat in the agent's box.
    if let Some(n) = row
        .strip_prefix("[Image #")
        .and_then(|r| r.strip_suffix(']'))
    {
        let path = paste.trim();
        return digits(n) && path.starts_with('/') && !path.contains('\n');
    }
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (row, paste) = (words(row.trim_matches('…')), words(paste));
    !row.is_empty() && paste.starts_with(&row)
}

/// v1a-22: a decision on `screen` other than the picker itself (its "Select model" line through its own
/// "Enter to set as default … Esc to cancel" hint), which a failing switch's Esc would answer. v1a-24: a background
/// line is no decision (it does not keep the picker open) and hides none (see `decision`).
pub(super) fn dialog_beside_picker(screen: &str) -> Option<waiting::screen::Detection> {
    let mut lines: Vec<&str> = screen.lines().collect();
    if let Some(top) = lines.iter().rposition(|l| l.trim() == "Select model")
        && let Some(end) = lines[top..].iter().position(|l| {
            let l = l.to_lowercase();
            // 2.1.310 ends the picker with its key hints, 2.1.318 draws none and ends it with the effort line.
            l.contains("enter to set as default") && l.contains("esc to cancel")
                || l.contains("effort") && l.contains("to adjust")
        })
    {
        // The picker alone reads as an unclassified prompt; anything else inside it is a dialog.
        let picker: Vec<&str> = lines.drain(top..=top + end).collect();
        if let Some(found) = decision(&picker).filter(|d| d.kind != queue::Kind::Dialog) {
            return Some(found);
        }
    }
    decision(&lines)
}

/// The lines' words in one lower-case run, so a sentence the terminal wrapped still reads whole.
pub(super) fn flat_words(lines: &[&str]) -> String {
    lines
        .iter()
        .flat_map(|l| l.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Outcome of reading Claude's footer permission mode row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FooterMode {
    /// A recognized mode row is drawn (`manual`, `accept edits`, `plan`, `auto`, `bypass permissions`).
    Known(String),
    /// Claude's `dontAsk`. The core has no such mode, so the row of the session gets the same as for `Unknown`.
    DontAsk,
    /// A mode row (`⏵⏵ ...` / `⏸ ...`) is drawn, but its mode name is unrecognized (fail closed).
    Unknown,
    /// No mode row is drawn in the footer (composer absent or transiently missing).
    Absent,
}

/// CHAT-PERMCHIP: reads Claude's footer permission mode row, distinguishing an absent footer from
/// an explicit unrecognized mode row so callers never fall back to stale `ran_mode` on unknown modes.
pub(super) fn footer_mode(screen: &str, kind: AgentKind) -> FooterMode {
    if kind != AgentKind::Claude || composer(screen, kind).is_none() {
        return FooterMode::Absent;
    }
    let rows: Vec<&str> = screen.trim_end().lines().collect();
    let Some(at) = prompt_row(&rows, kind) else {
        return FooterMode::Absent;
    };
    // A named top rule can be the only surviving rule. Never read above the prompt.
    let below = &rows[at + 1..];
    let start = below
        .iter()
        .position(|r| !r.is_empty() && r.chars().all(|c| c == '─'))
        .map_or(0, |i| i + 1);
    let mut saw_mode_row = false;
    for row in &below[start..] {
        let row = row.trim_start();
        let row = ["-- INSERT --", "-- NORMAL --", "-- VISUAL --"]
            .into_iter()
            .find_map(|prefix| row.strip_prefix(prefix))
            .unwrap_or(row)
            .trim_start();
        let Some(r) = ["⏵⏵ ", "▸▸ ", "⏸ "]
            .into_iter()
            .find_map(|mark| row.strip_prefix(mark))
        else {
            continue;
        };
        saw_mode_row = true;
        let name = r.split_once(" on").map_or(r, |(n, _)| n);
        if name == "don't ask" {
            return FooterMode::DontAsk;
        }
        if let Some(m) = [
            "manual",
            "accept edits",
            "plan",
            "auto",
            "bypass permissions",
        ]
        .into_iter()
        .find(|m| name == *m || name.strip_suffix(" mode") == Some(m))
        {
            return FooterMode::Known(m.into());
        }
    }
    if saw_mode_row {
        FooterMode::Unknown
    } else {
        FooterMode::Absent
    }
}

/// CHAT-PERMCHIP: the permission mode in the footer Claude draws under its input box ("⏸ manual mode on",
/// "⏵⏵ accept edits on (shift+tab to cycle)", ...), or `None` when there is no box (see `composer`: a dialog or
/// choice also gives none), no footer row names a mode, or the name is one this build does not know. Claude 2.1.310.
pub(super) fn permission_mode(screen: &str, kind: AgentKind) -> Option<String> {
    match footer_mode(screen, kind) {
        FooterMode::Known(m) => Some(m),
        FooterMode::DontAsk | FooterMode::Unknown | FooterMode::Absent => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vim_prompt_with_custom_status() {
        let kind = AgentKind::Claude;
        for mode in ["INSERT", "NORMAL", "VISUAL"] {
            let screen = crate::delivery::vim_screen(mode);
            assert_eq!(composer(&screen, kind).as_deref(), Some(""));
            assert_eq!(box_text(&screen, kind).as_deref(), Some(""));
            assert_eq!(
                footer_mode(&screen, kind),
                FooterMode::Known("bypass permissions".into())
            );
            assert_eq!(
                permission_mode(&screen, kind).as_deref(),
                Some("bypass permissions")
            );
            let unknown = screen.replace("bypass permissions", "something new");
            assert_eq!(footer_mode(&unknown, kind), FooterMode::Unknown);
            assert_eq!(permission_mode(&unknown, kind), None);
            for menu in [" ❯ 1. Yes", " › Option"] {
                assert_eq!(composer(&format!("{screen}\n{menu}"), kind), None);
            }
        }
        let lost = "──── name ─\n> draft\n  -- INSERT -- ▸▸ auto mode on (shift+tab to cycle)";
        assert_eq!(permission_mode(lost, kind).as_deref(), Some("auto"));
    }
}
