//! Screens of text an agent only shows that reads like a dialog, row by row. Two tests read them: what the screen
//! reader makes of them (tests/waiting_sources.rs) and what a delivery does with them (src/sessions/tests/
//! shown_tests.rs). Every dialog's words are joined from pieces: a seat that prints this file must not read as
//! waiting itself. All frames are built by hand from the agents' layouts, none is a recorded screen.
use super::AgentKind;

pub const COLUMN: usize = 60;
pub const WORKING: &str =
    "  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle) \u{b7} esc to interrupt";
pub fn rule(width: usize) -> String {
    "\u{2500}".repeat(width)
}
/// A guide about permission prompts, as the side pane shows the file: a line-number gutter, then the file's words.
/// They read like a prompt (its question, numbered options, the key footer) above, beside and below the input box.
pub fn guide() -> Vec<String> {
    let ask = ["Do you want", "to proceed?"].join(" ");
    [
        " docs/permissions-guide.md".to_string(),
        "  1  # How a permission prompt reads".into(),
        format!("  2  A prompt asks: {ask} [ ask ]"),
        "  3  ".into(),
        "  4  The agent stops and shows numbered options:".into(),
        "  5  ".into(),
        "  6      Bash command".into(),
        format!("  7      {ask}"),
        "  8      \u{276f} 1. Yes".into(),
        "  9        2. Yes, and don't ask again".into(),
        " 10        3. No".into(),
        " 11  ".into(),
        format!(" 12  Modes: [ ask ]  [ auto ]  {ask}"),
        " 13      Esc to cancel \u{b7} Tab to amend".into(),
    ]
    .into()
}
/// The rows of a Claude Code screen with its side pane open: the conversation column (`width` wide) on the left, the
/// pane right of a `│` bar, the status line under both.
pub fn paned(width: usize, conversation: &[&str], pane: &[String], status: &str) -> Vec<String> {
    let mut rows: Vec<String> = (0..conversation.len().max(pane.len()))
        .map(|i| {
            let left = conversation.get(i).copied().unwrap_or("");
            let right = pane.get(i).map_or("", String::as_str);
            format!("{left:<width$}\u{2502}{right}")
        })
        .collect();
    rows.push(status.into());
    rows
}

/// The eight frames, each with its agent's input box under the shown text: (name, agent, rows).
pub fn shown() -> Vec<(&'static str, AgentKind, Vec<String>)> {
    let line = rule(100);
    let column = rule(COLUMN);
    let ask = ["Do you want", "to proceed?"].join(" ");
    let run = ["Would you like to run", "the following command?"].join(" ");
    // The agents' folder-trust questions: a test's source that held them, printed by a working seat, was read as a
    // dialog (seen on a real seat: a "dialog" item from the screen, and a prompt to it refused).
    let trust = ["Trust this", "folder?"].join(" ");
    let safety = ["Is this a project you created", "or one you trust?"].join(" ");
    let (no, yes) = (
        ["No,", "exit"].join(" "),
        ["Yes, I trust", "this folder"].join(" "),
    );
    let short = rule(64);
    let claude_box = || {
        [
            line.clone(),
            "\u{276f} ".into(),
            line.clone(),
            WORKING.into(),
        ]
    };
    let codex_box = || {
        [
            "\u{203a} Ask Codex to do anything".to_string(),
            "".into(),
            "  gpt-5.2-codex high \u{b7} ~/project".into(),
        ]
    };
    let frame = |rows: Vec<String>, bottom: &[String]| [rows, bottom.to_vec()].concat();
    vec![
        (
            // Claude Code's side pane shows the guide; the conversation works on beside it.
            "pane",
            AgentKind::Claude,
            paned(
                COLUMN,
                &[
                    "\u{23fa} Update(docs/permissions-guide.md)",
                    "  \u{23bf}  Updated docs/permissions-guide.md with 9 additions",
                    "",
                    "\u{273b} Working\u{2026} (41s \u{b7} esc to interrupt)",
                    "",
                    column.as_str(),
                    "\u{276f} ",
                    column.as_str(),
                ],
                &guide(),
                WORKING,
            ),
        ),
        (
            // A lead's own words at the end of its turn: it tells the user that a worker waits on a trust screen
            // (seen on a real lead: read as blocked, a "dialog" item with no choices).
            "prose",
            AgentKind::Claude,
            vec![
                "\u{23fa} The review has not started yet. The Reviewer (Codex) waits on".into(),
                "  a folder-trust screen, and only you can answer that screen.".into(),
                "".into(),
                format!("  \u{2192} What the screen asks. It asks \"{trust}\" for the"),
                "  worktree repo/mod, and it saves your answer.".into(),
                "".into(),
                "  \u{2192} Your choices. Choose \"1. Trust and continue\" in the Reviewer".into(),
                "  session, and the review starts. Choose \"2. Quit\", and there".into(),
                "  is no review.".into(),
                "".into(),
                "  Do you want to trust the folder for the Reviewer session?".into(),
                "".into(),
                "\u{273b} Worked for 7s".into(),
                "".into(),
                short.clone(),
                "\u{276f} ".into(),
                short,
                "  \u{23f5}\u{23f5} bypass permissions on (shift+tab to cycle) \u{b7} \u{2190} 2 agents"
                    .into(),
            ],
        ),
        (
            // A test's source in tool output: the words of Codex's trust question in one line of code.
            "trust-source",
            AgentKind::Claude,
            frame(
                vec![
                    "\u{23fa} Bash(sed -n 1,12p crates/nunchiro-core/tests/waiting_sources.rs)".into(),
                    format!(
                        "  \u{23bf}  screen.feed(b\"{trust}\\r\\n1. Trust and continue\\r\\n2. Quit\");"
                    ),
                    "     let item = screen.detect(AgentKind::Codex).unwrap();".into(),
                    "".into(),
                    "\u{2736} Working\u{2026} (2s \u{b7} esc to interrupt)".into(),
                    "".into(),
                ],
                &claude_box(),
            ),
        ),
        (
            // A file view that holds both agents' trust questions row for row, as a dialog would draw them.
            "trust-file",
            AgentKind::Claude,
            frame(
                vec![
                    "\u{23fa} Read(docs/start-screens.md)".into(),
                    format!("  \u{23bf}  {trust}"),
                    "     1. Trust and continue".into(),
                    "     2. Quit".into(),
                    format!("     {safety}"),
                    format!("     \u{276f} {no}"),
                    format!("       {yes}"),
                    "     Enter to confirm \u{b7} Esc to cancel".into(),
                    "".into(),
                    "\u{2736} Working\u{2026} (2s \u{b7} esc to interrupt)".into(),
                    "".into(),
                ],
                &claude_box(),
            ),
        ),
        (
            "trust-codex",
            AgentKind::Codex,
            frame(
                vec![
                    "\u{203a} show me the start screens file".into(),
                    "".into(),
                    "\u{2022} Ran cat docs/start-screens.md".into(),
                    format!("  \u{2514} {trust}"),
                    "    1. Trust and continue".into(),
                    "    2. Quit".into(),
                    "".into(),
                    "\u{2022} Working (4s \u{2022} esc to interrupt)".into(),
                    "".into(),
                ],
                &codex_box(),
            ),
        ),
        (
            // A diff hunk in tool output: numbered lines, a prompt's question and its key footer.
            "diff",
            AgentKind::Claude,
            frame(
                vec![
                    "\u{23fa} Bash(git diff docs/prompts.md)".into(),
                    "  \u{23bf}  @@ -1,4 +1,8 @@".into(),
                    "     1. Read the command".into(),
                    "     2. Answer the prompt".into(),
                    format!("     +{ask}"),
                    "     +\u{276f} 1. Yes".into(),
                    "     +  2. No".into(),
                    "     +Esc to cancel \u{b7} Tab to amend".into(),
                    "".into(),
                    "\u{2736} Working\u{2026} (9s \u{b7} esc to interrupt)".into(),
                    "".into(),
                ],
                &claude_box(),
            ),
        ),
        (
            // The agent quotes a question it was asked earlier.
            "quote",
            AgentKind::Claude,
            frame(
                vec![
                    "\u{276f} what did you ask me before?".into(),
                    "".into(),
                    "\u{23fa} Earlier this session showed:".into(),
                    "".into(),
                    "  > Which colour?".into(),
                    "  > \u{276f} 1. red".into(),
                    "  >   2. blue".into(),
                    "  > Enter to select \u{b7} Esc to cancel".into(),
                    "".into(),
                    "\u{2736} Working\u{2026} (3s \u{b7} esc to interrupt)".into(),
                    "".into(),
                ],
                &claude_box(),
            ),
        ),
        (
            // Codex shows a file that holds its own approval prompt, above its composer.
            "codex",
            AgentKind::Codex,
            frame(
                vec![
                    "\u{203a} show me the approvals guide".into(),
                    "".into(),
                    "\u{2022} Ran cat docs/approvals.md".into(),
                    format!("  \u{2514} {run}"),
                    "      $ rm -rf build".into(),
                    "    \u{203a} 1. Yes, proceed (y)".into(),
                    "      2. No, and tell Codex what to do differently (esc)".into(),
                    "    Press enter to confirm or esc to cancel".into(),
                    "".into(),
                    "\u{2022} Working (12s \u{2022} esc to interrupt)".into(),
                    "".into(),
                ],
                &codex_box(),
            ),
        ),
    ]
}
