//! Bounded current-screen VT reader; scrollback never supplies a fresh decision.
use super::start::{START_LABELS, START_NO, start_rows};
use crate::{
    api::AgentKind,
    queue::{Choice, Kind},
};
#[derive(Debug)]
pub struct Detection {
    pub kind: Kind,
    pub text: String,
    pub choices: Vec<Choice>,
}
#[cfg(test)]
thread_local!(pub(crate) static TEXT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
// Keep both attributes above the Unicode bits so scrolling and erasing move them with the character.
const FAINT: u32 = 1 << 31;
const HINT_GREY: u32 = 1 << 30;
const SPACE: u32 = ' ' as u32;
fn plain(cell: u32) -> char {
    char::from_u32(cell & !(FAINT | HINT_GREY)).unwrap_or('\u{fffd}')
}
fn colour(args: &mut impl Iterator<Item = usize>) -> u32 {
    // Consume colour parameters together so their 2 cannot enable faint. Claude draws its light hint at index 240.
    let grey = match (args.next(), args.next()) {
        (Some(2), red) => [red, args.next(), args.next()] == [Some(95); 3],
        (Some(5), Some(240)) => true,
        _ => false,
    };
    if grey { HINT_GREY } else { 0 }
}

pub struct Screen {
    cells: Vec<Vec<u32>>,
    cols: usize,
    rows: usize,
    x: usize,
    y: usize,
    saved: (usize, usize),
    escape: Vec<u8>,
    string: bool,
    utf8: Vec<u8>,
    style: u32,
    /// Something was written or erased here since this screen was made (a mode switch or a cursor move is neither).
    drawn: bool,
    /// Look 1117 v11 A-S3-7: the program in front switched to the alternate screen (`CSI ? 1049 h`, 1047, 47): a
    /// full-screen program (vim, less) waiting for keys. Kept through a resize by its caller.
    pub(crate) alt: bool,
    /// The session's start is over (`note_box`, `mark_started`): so a start dialog's rows read
    /// later (a transcript view, a redraw caught before its box) are no card. Kept through a reset and a resize.
    pub(crate) started: std::sync::atomic::AtomicBool,
    /// A start dialog was read on this screen and made a card (`detect_in`): Codex's composer after it ends the start.
    asked: std::sync::atomic::AtomicBool,
    // Rendered text, dropped by `feed`; the idle tick reads an unchanged screen every 50 ms.
    text_cache: std::sync::OnceLock<String>,
    // S9: what `read_once` read from this text (the permission mode footer), dropped with `text_cache`.
    read_cache: std::sync::OnceLock<Option<String>>,
    // W35 picker: `read_fast`'s slot (Claude's fast mode ↯), dropped with `text_cache`.
    fast_cache: std::sync::OnceLock<Option<Option<bool>>>,
    // `shows_dialog`'s slot, dropped with `text_cache`; and when output last changed this screen (`unsettled`).
    shows_cache: std::sync::OnceLock<bool>,
    // Idle tick: cached `has_non_bg_dialog` (0 = unset, 1 = false, 2 = true), cleared on `feed`, `fit`, `mark_started`.
    non_bg_cache: std::sync::atomic::AtomicU8,
    changed: std::time::Instant,
}
impl Screen {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.clamp(1, 500);
        let rows = rows.clamp(1, 300);
        Self {
            cells: vec![vec![SPACE; cols]; rows],
            cols,
            rows,
            x: 0,
            y: 0,
            saved: (0, 0),
            escape: vec![],
            string: false,
            utf8: vec![],
            style: 0,
            drawn: false,
            alt: false,
            started: std::sync::atomic::AtomicBool::new(false),
            asked: std::sync::atomic::AtomicBool::new(false),
            text_cache: std::sync::OnceLock::new(),
            read_cache: std::sync::OnceLock::new(),
            fast_cache: std::sync::OnceLock::new(),
            shows_cache: std::sync::OnceLock::new(),
            non_bg_cache: std::sync::atomic::AtomicU8::new(0),
            changed: std::time::Instant::now(),
        }
    }
    pub(crate) fn drawn(&self) -> bool {
        self.drawn
    }
    /// Lane w96: every cell is a space (a redraw that has cleared the screen and not yet drawn on it).
    pub(crate) fn blank(&self) -> bool {
        self.cells.iter().flatten().all(|c| *c == SPACE)
    }
    /// This screen at another size, as a terminal keeps what it shows through a resize: rows leave at the top while
    /// the cursor is below the new last row, then rows and columns are cut or added at the bottom and the right.
    /// shortcut: a narrower size cuts long rows where xterm re-wraps them, so a prompt wider than the new size may
    /// not read; re-wrap here if an agent is seen to skip its redraw after getting narrower.
    pub(crate) fn fit(mut self, cols: usize, rows: usize) -> Self {
        let (cols, rows) = (cols.clamp(1, 500), rows.clamp(1, 300));
        while self.cells.len() > rows && self.y >= rows {
            self.cells.remove(0);
            self.y -= 1;
        }
        self.cells.resize(rows, vec![SPACE; cols]);
        for row in &mut self.cells {
            row.resize(cols, SPACE);
        }
        (self.cols, self.rows) = (cols, rows);
        (self.x, self.y) = (self.x.min(cols - 1), self.y.min(rows - 1));
        self.saved = (self.saved.0.min(cols - 1), self.saved.1.min(rows - 1));
        self.text_cache.take();
        self.read_cache.take();
        self.fast_cache.take();
        self.shows_cache.take();
        self.non_bg_cache
            .store(0, std::sync::atomic::Ordering::Relaxed);
        self
    }
    pub fn feed(&mut self, bytes: &[u8]) {
        self.text_cache.take();
        self.read_cache.take();
        self.fast_cache.take();
        self.shows_cache.take();
        self.non_bg_cache
            .store(0, std::sync::atomic::Ordering::Relaxed);
        if !bytes.is_empty() {
            self.changed = std::time::Instant::now();
        }
        for &b in bytes {
            if !self.utf8.is_empty() && !(0x80..=0xbf).contains(&b) {
                self.utf8.clear();
                self.put('\u{fffd}');
            }
            if self.string {
                if b == 7 || b == b'\\' && self.escape.last() == Some(&27) {
                    self.string = false;
                    self.escape.clear();
                } else if b == 27 {
                    self.escape = vec![27];
                } else {
                    self.escape.clear();
                }
                continue;
            }
            if !self.escape.is_empty() {
                self.escape.push(b);
                if self.escape.len() > 256 {
                    self.escape.clear();
                    continue;
                }
                if self.escape.len() == 2 {
                    match b {
                        b']' | b'P' | b'^' | b'_' => {
                            self.string = true;
                            self.escape.clear();
                        }
                        b'[' | b'(' | b')' => {}
                        b'7' => {
                            self.saved = (self.x, self.y);
                            self.escape.clear();
                        }
                        b'8' => {
                            (self.x, self.y) = self.saved;
                            self.escape.clear();
                        }
                        _ => self.escape.clear(),
                    }
                } else if self.escape[1] == b'[' && (0x40..=0x7e).contains(&b) {
                    let seq = std::mem::take(&mut self.escape);
                    self.csi(&seq[2..seq.len() - 1], b);
                } else if self.escape[1] != b'[' {
                    self.escape.clear();
                }
                continue;
            }
            match b {
                27 => {
                    self.escape.push(b);
                    self.utf8.clear();
                }
                b'\r' => self.x = 0,
                b'\n' | 11 | 12 => self.newline(),
                8 => self.x = self.x.saturating_sub(1),
                9 => self.x = ((self.x / 8 + 1) * 8).min(self.cols - 1),
                0..=31 | 127 => {}
                _ => {
                    self.utf8.push(b);
                    match std::str::from_utf8(&self.utf8) {
                        Ok(s) => {
                            let chars: Vec<_> = s.chars().collect();
                            self.utf8.clear();
                            for ch in chars {
                                self.put(ch);
                            }
                        }
                        Err(e) if e.error_len().is_none() && self.utf8.len() < 4 => {}
                        _ => {
                            self.utf8.clear();
                            self.put('\u{fffd}');
                        }
                    }
                }
            }
        }
    }
    fn blank_rows(&mut self, from: usize, to: usize) {
        self.cells[from..to].iter_mut().for_each(|r| r.fill(SPACE));
    }
    fn newline(&mut self) {
        self.y += 1;
        if self.y >= self.rows {
            self.cells.rotate_left(1);
            self.cells[self.rows - 1].fill(SPACE);
            self.y = self.rows - 1;
        }
    }
    fn put(&mut self, ch: char) {
        if ('\u{300}'..='\u{36f}').contains(&ch) {
            return;
        }
        if self.x >= self.cols {
            self.x = 0;
            self.newline();
        }
        self.drawn = true;
        let style = if ch == ' ' { 0 } else { self.style };
        self.cells[self.y][self.x] = ch as u32 | style;
        self.x += 1;
        if wide(ch) {
            if self.x < self.cols {
                self.cells[self.y][self.x] = 0;
            }
            self.x += 1;
        }
    }
    fn csi(&mut self, raw: &[u8], command: u8) {
        let text = String::from_utf8_lossy(raw);
        let params: Vec<usize> = text
            .trim_start_matches(['?', '>', '!'])
            .split(';')
            .map(|n| n.parse().unwrap_or(0))
            .collect();
        let a = params.first().copied().unwrap_or(0);
        let n = a.max(1);
        let b = params.get(1).copied().unwrap_or(1).max(1);
        self.drawn |= b"JKP@XSTLM".contains(&command);
        match command {
            b'H' | b'f' => {
                self.y = n.saturating_sub(1).min(self.rows - 1);
                self.x = b.saturating_sub(1).min(self.cols - 1);
            }
            b'A' => self.y = self.y.saturating_sub(n),
            b'B' => self.y = self.y.saturating_add(n).min(self.rows - 1),
            b'C' => self.x = self.x.saturating_add(n).min(self.cols - 1),
            b'D' => self.x = self.x.saturating_sub(n),
            b'E' => {
                self.x = 0;
                self.y = self.y.saturating_add(n).min(self.rows - 1);
            }
            b'F' => {
                self.x = 0;
                self.y = self.y.saturating_sub(n);
            }
            b'G' | b'`' => self.x = n.saturating_sub(1).min(self.cols - 1),
            b'd' => self.y = n.saturating_sub(1).min(self.rows - 1),
            b'J' => match a {
                0 => {
                    self.cells[self.y][self.x.min(self.cols)..].fill(SPACE);
                    self.blank_rows(self.y + 1, self.rows);
                }
                1 => {
                    self.blank_rows(0, self.y);
                    self.cells[self.y][..=self.x.min(self.cols - 1)].fill(SPACE);
                }
                2 | 3 => self.blank_rows(0, self.rows),
                _ => {}
            },
            b'K' => match a {
                0 => self.cells[self.y][self.x.min(self.cols)..].fill(SPACE),
                1 => self.cells[self.y][..=self.x.min(self.cols - 1)].fill(SPACE),
                2 => self.cells[self.y].fill(SPACE),
                _ => {}
            },
            b'P' => {
                let x = self.x.min(self.cols - 1);
                let n = n.min(self.cols - x);
                self.cells[self.y].drain(x..x + n);
                self.cells[self.y].extend(vec![SPACE; n]);
            }
            b'@' => {
                let x = self.x.min(self.cols - 1);
                for _ in 0..n.min(self.cols - x) {
                    self.cells[self.y].insert(x, SPACE);
                    self.cells[self.y].pop();
                }
            }
            b'X' => {
                let x = self.x.min(self.cols - 1);
                self.cells[self.y][x..x.saturating_add(n).min(self.cols)].fill(SPACE);
            }
            b'S' => {
                let s = n.min(self.rows);
                self.cells.rotate_left(s);
                self.blank_rows(self.rows - s, self.rows);
            }
            b'T' => {
                let s = n.min(self.rows);
                self.cells.rotate_right(s);
                self.blank_rows(0, s);
            }
            b'L' => {
                let s = n.min(self.rows - self.y);
                self.cells[self.y..].rotate_right(s);
                self.blank_rows(self.y, self.y + s);
            }
            b'M' => {
                let s = n.min(self.rows - self.y);
                self.cells[self.y..].rotate_left(s);
                self.blank_rows(self.rows - s, self.rows);
            }
            // Look 1117 v11 A-S3-7: the alternate screen on and off (`CSI ? 1049 h` / `l`, and the older 1047 and 47).
            b'h' | b'l'
                if text.starts_with('?')
                    && params.iter().any(|p| matches!(p, 47 | 1047 | 1049)) =>
            {
                self.alt = command == b'h'
            }
            // Plain `CSI s` and `CSI u` only. With a marker, `u` is the kitty keyboard protocol (`CSI ? u` asks,
            // `CSI > 1 u` pushes, `CSI < u` pops, `CSI = 1 u` sets): Claude 2.1.326 sends `CSI ? u` after it draws its
            // "Adding a new directory" question, and read as a restore it moved the cursor home, so the rows Claude
            // drew next (the cursor mark on an option) landed at the top of the screen.
            b's' if !text.starts_with(['?', '>', '<', '=']) => self.saved = (self.x, self.y),
            b'u' if !text.starts_with(['?', '>', '<', '=']) => (self.x, self.y) = self.saved,
            b'm' if !text.starts_with(['?', '>', '!']) => {
                let mut args = params.into_iter();
                while let Some(code) = args.next() {
                    match code {
                        0 => self.style = 0,
                        2 => self.style |= FAINT,
                        22 => self.style &= !FAINT,
                        30..=37 | 39 | 90..=97 => self.style &= !HINT_GREY,
                        38 => self.style = (self.style & FAINT) | colour(&mut args),
                        48 | 58 => {
                            colour(&mut args);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    pub fn text(&self) -> String {
        self.text_cache
            .get_or_init(|| {
                #[cfg(test)]
                TEXT_CALLS.with(|c| c.set(c.get() + 1));
                self.cells
                    .iter()
                    .map(|r| {
                        r.iter()
                            .filter(|c| **c != 0)
                            .map(|c| plain(*c))
                            .collect::<String>()
                            .trim_end()
                            .to_string()
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .clone()
    }
    /// Nonempty input drawn entirely faint or in Claude’s hint grey.
    pub(crate) fn composer_faint(&self) -> bool {
        let Some(at) = self.composer_row() else {
            return false;
        };
        let row = &self.cells[at];
        let claude = matches!(plain(row[0]), '❯' | '>');
        let mut text = row[1..]
            .iter()
            .filter(|c| **c != 0 && !plain(**c).is_whitespace())
            .peekable();
        text.peek().is_some() && text.all(|c| c & FAINT != 0 || claude && c & HINT_GREY != 0)
    }
    /// Last column-zero composer mark (❯, › or a confirmed Vim >), indexed as in text().
    pub(crate) fn composer_row(&self) -> Option<usize> {
        let mut vim = None;
        self.cells.iter().rposition(|r| match plain(r[0]) {
            '❯' | '›' => true,
            '>' => *vim.get_or_insert_with(|| vim_box(&self.text())),
            _ => false,
        })
    }
    /// S9: `read` of this screen's text, run once per screen change: snapshots read an unchanged screen many times a
    /// second. One reader per screen (the session's permission mode); a second reader would need its own slot.
    pub(crate) fn read_once(&self, read: impl FnOnce(&str) -> Option<String>) -> Option<String> {
        self.read_cache.get_or_init(|| read(&self.text())).clone()
    }
    /// Ticket 1010: Claude's `↯` in its footer, the rows under its input box (after the last `❯` row and the rule that
    /// closes the box): `Some(true)` when it is faint (Claude dims it while fast mode cools down), `None` with no `↯`
    /// there. One typed into the box or printed in the chat is not in these rows.
    pub(crate) fn fast_mark(&self) -> Option<bool> {
        let at = self.cells.iter().rposition(|r| plain(r[0]) == '❯')?;
        self.cells[at + 1..]
            .iter()
            .skip_while(|r| plain(r[0]) != '─')
            .flatten()
            .find(|c| plain(**c) == '\u{21AF}')
            .map(|c| c & FAINT != 0)
    }
    /// W35 picker: `read_once`'s second slot, for the fast mode sign: `fast_mark` while `boxed` finds Claude's input box
    /// in this screen's text, `None` when the box is not on the screen.
    pub(crate) fn read_fast(&self, boxed: impl FnOnce(&str) -> bool) -> Option<Option<bool>> {
        *self
            .fast_cache
            .get_or_init(|| boxed(&self.text()).then(|| self.fast_mark()))
    }
    pub fn reset(&mut self) {
        let started = self.started();
        *self = Self::new(self.cols, self.rows);
        self.started = started.into();
    }
    /// The session's start is over (its first hook after SessionStart, `note_box`, or a start that was over before
    /// the core restarted): start dialogs make no card from here.
    pub(crate) fn mark_started(&self) {
        if !self
            .started
            .swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            self.non_bg_cache
                .store(0, std::sync::atomic::Ordering::Relaxed);
        }
    }
    pub(crate) fn started(&self) -> bool {
        self.started.load(std::sync::atomic::Ordering::Relaxed)
    }
    /// Notes the agent's input box in `text` (this screen's text): a row from the first column that starts with `❯`
    /// (Claude) or `›` (Codex) and is no numbered choice. True when it is there. Claude's box ends its start. Codex's
    /// alone does not (Codex 0.162.1 draws its composer for a moment before its sign-in screen): a Codex start ends
    /// with its composer once a start dialog was read (it was answered, or it never was one), with a running turn on
    /// the screen, or with its first hook after SessionStart (`mark_started`; a Codex with a hooks file of its own
    /// runs none of the core's general hooks).
    /// shortcut: Codex's update screen answered, a composer for a moment, then its sign-in screen: that sign-in screen
    /// gets no card. Nunchiro keeps the update screen off; if that changes, let the composer end the start only when
    /// no key went to the agent since the dialog was read.
    pub(crate) fn note_box(&self, kind: AgentKind, text: &str) -> bool {
        let boxed = kind == AgentKind::Claude && vim_box(text)
            || text
                .lines()
                .any(|l| l.starts_with(['\u{276f}', '\u{203a}']) && choice_row(l).is_none());
        let asked = self.asked.load(std::sync::atomic::Ordering::Relaxed);
        if boxed && (kind == AgentKind::Claude || asked) || text.contains("esc to interrupt") {
            self.mark_started();
        }
        boxed
    }
    pub fn detect(&self, kind: AgentKind) -> Option<Detection> {
        if kind == AgentKind::Shell {
            return None;
        }
        self.detect_in(kind, &self.text())
    }
    /// Idle tick: whether `detect(kind)` finds a non-Background dialog, cached until the screen changes or `started` flips.
    /// Encodes `(started, yes)` in the byte so even a direct write to `started` cannot serve a stale result.
    pub(crate) fn has_non_bg_dialog(&self, kind: AgentKind) -> bool {
        if kind == AgentKind::Shell {
            return false;
        }
        let started = self.started();
        let cached = self.non_bg_cache.load(std::sync::atomic::Ordering::Relaxed);
        if cached != 0 && ((cached >= 3) == started) {
            return cached == 2 || cached == 4;
        }
        let yes = self
            .detect(kind)
            .is_some_and(|d| d.kind != Kind::Background);
        let code = match (started, yes) {
            (false, false) => 1,
            (false, true) => 2,
            (true, false) => 3,
            (true, true) => 4,
        };
        self.non_bg_cache
            .store(code, std::sync::atomic::Ordering::Relaxed);
        yes
    }
    /// `detect` on `text`, which must be this screen's `text()` (the observe pass builds it once for two readers).
    pub fn detect_in(&self, kind: AgentKind, text: &str) -> Option<Detection> {
        if kind == AgentKind::Shell {
            return None;
        }
        // A dialog is read only where the agent draws its own: in the conversation column (`conversation`), under
        // the agent's input row when its box is up (`under_box`), and by the words of the prompt's own region
        // (`prompt_region`). Text the agent only shows (a file in the side pane, a diff, tool output, a quoted
        // prompt) is outside it, whatever it says.
        let column = conversation(kind, text);
        let text = column.as_deref().unwrap_or(text);
        self.read(kind, text, under_box(kind, text), true)
    }
    /// The whole screen reads as a dialog that holds a prompt (a permission, a question, a start dialog), though
    /// `detect_in` reads none in the agent's own region. That is text the agent only shows above its input box, or a
    /// dialog still being drawn over the frame before it (Claude draws top down, the old box under it erased last).
    /// The screen cannot tell the two apart, so it is no card. Read without `live_start`: the old frame still under a
    /// start question being drawn keeps its rows from ending the screen.
    fn shows_dialog(&self, kind: AgentKind) -> bool {
        *self.shows_cache.get_or_init(|| {
            let text = self.text();
            kind != AgentKind::Shell
                && self.detect_in(kind, &text).is_none()
                && self.read(kind, &text, &text, false).is_some_and(|d| {
                    matches!(d.kind, Kind::Permission | Kind::Question | Kind::Dialog)
                })
        })
    }
    /// Such a screen (`shows_dialog`) that output changed less than `settle` ago: not current for typing into it. A
    /// dialog being drawn is whole once its output has stopped, and is a card then; text the agent only shows is
    /// still there, and a send may go.
    pub(crate) fn unsettled(&self, kind: AgentKind, settle: std::time::Duration) -> bool {
        self.changed.elapsed() < settle && self.shows_dialog(kind)
    }
    /// Pins the screen's last-change timestamp ahead of now so settle-time tests do not race with wall-clock load.
    #[cfg(test)]
    pub(crate) fn pin_unsettled_for_test(&mut self) {
        self.changed = std::time::Instant::now() + std::time::Duration::from_secs(60);
    }
    /// Sets the screen's last-change timestamp directly for deterministic settle-time tests.
    #[cfg(test)]
    pub(crate) fn set_changed_for_test(&mut self, at: std::time::Instant) {
        self.changed = at;
    }
    /// What `text` (the rows a dialog may be in) reads as; `shown` is the whole conversation: the input box and a
    /// start dialog are read from it. `live`: a trust question counts only as the live screen (`live_start`).
    fn read(&self, kind: AgentKind, shown: &str, text: &str, live: bool) -> Option<Detection> {
        let normalized = prompt_region(kind, text)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let trust = normalized.contains("trust this folder?")
            || normalized.contains("is this a project you created or one you trust")
            // Claude 2.1.326: the same question for a folder given with `--add-dir` ("Adding a new directory").
            || normalized.contains("is this a directory you created or one you trust")
            || normalized.contains("allow external claude.md file imports?");
        // w25-m: the same questions cut off by a short window (`cut_off`): no options to read, still the user's.
        let trust = trust || normalized.contains(CUT_OFF) || start_rows(text);
        // Ticket 1192: only a question that is the live screen; its words inside a diff, a file view or tool output
        // (an agent editing a test fixture) never make a dialog.
        let trust = trust && (!live || live_start(text));
        let (mut choices, cursors) = Self::choices(text);
        // Ticket 1190: Claude draws its folder-trust rows unnumbered (an Ink list moved by arrows), so `choices` reads
        // none. Its two rows are the card's choices only while the whole question is on the screen with the cursor on
        // its first row, before the start is over: the core's Yes takes nothing else, so no card offers a Yes it refuses.
        // Yes keeps `changes_settings` (trust loads the folder's own settings): every generic path still refuses it,
        // and only the owner's click takes it (`Sessions::answer_inner`, `queue::trusts_folder`).
        if choices.is_empty()
            && trust_folder(text).is_some()
            && !cut_off(text)
            && cursor_on_yes(text, crate::queue::TRUST_YES) == Some(false)
            && !self.started()
        {
            choices = vec![
                Choice {
                    label: "No, exit".into(),
                    keys: vec!["esc".into()],
                    changes_settings: false,
                },
                Choice {
                    label: crate::queue::TRUST_YES.into(),
                    keys: vec!["down".into(), "enter".into()],
                    changes_settings: true,
                },
            ];
        }
        let permission = normalized.contains("do you want to proceed?")
            || normalized.contains("would you like to run the following command")
            || normalized.contains("allow ") && normalized.contains("this time")
            // v1b-12: Claude Code's file edit, create and overwrite prompts. Only as a prompt (two choices or a
            // cancel hint), never agent prose; and a question asking the same words ("Enter to select") stays one.
            || !normalized.contains("enter to select")
                && (choices.len() >= 2 || normalized.contains("esc to cancel"))
                && ["do you want to make this edit to", "do you want to create", "do you want to overwrite"]
                    .iter()
                    .any(|p| normalized.contains(p));
        // A start dialog only before the start is over, never over a permission prompt (an edit to a file holding its
        // words), and only as the last fallback: it never changes a question, a plan or a notice.
        let boxed = self.note_box(kind, shown);
        let start = (!permission && !boxed && !self.started())
            .then(|| start_dialog(shown))
            .flatten();
        let plan = choices.len() >= 2 && plan_dialog(&normalized);
        // Look 1117 v13 N13-S3-4: Codex's rate-limit nudge only switches this session's model or keeps it (its "never show
        // again" changes settings and stays terminal-only), so it is a question. Its list takes the digit alone: a digit
        // picks and closes it (Codex `ListSelectionView`), so an Enter after it would reach the composer.
        let rate_limit = kind == AgentKind::Codex
            && choices.len() >= 2
            && normalized.contains("approaching rate limits");
        if rate_limit {
            for choice in &mut choices {
                choice.keys.retain(|k| k != "enter");
            }
        }
        let question = normalized.contains("question 1/")
            || rate_limit
            || (normalized.contains("enter to select") || plan) && !permission && !trust;
        let background = normalized.contains("shell still running")
            || normalized.contains("shells still running");
        // Fail closed only for an idle choice prompt: one cursor line plus a confirm/cancel hint.
        // "esc to interrupt" (a working agent) and quoted `>` lists never match.
        // Look 1117 v12 N12-S2-2: Codex's popups end "enter select · esc back" (its rate-limit model switch) or "Press
        // enter to confirm or esc to go back".
        let unclassified_prompt = choices.len() >= 2
            && cursors == 1
            && [
                "enter to confirm",
                "enter to select",
                "esc to cancel",
                "enter select",
                "esc to go back",
            ]
            .iter()
            .any(|hint| normalized.contains(hint));
        // Any other prompt on the screen is the card, with its own text (Codex's edit approval under a start dialog's
        // rows that the agent printed).
        let start = start.filter(|_| !(trust || question || background || unclassified_prompt));
        if start.is_some() {
            self.asked.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let item_kind = if trust {
            Kind::Dialog
        } else if permission {
            Kind::Permission
        } else if question {
            Kind::Question
        } else if background {
            Kind::Background
        } else if unclassified_prompt || start.is_some() {
            Kind::Dialog
        } else {
            return None;
        };
        // A start dialog's card is its own rows (`start_dialog`); any other prompt keeps its region.
        let region = start.unwrap_or_else(|| prompt_region(kind, text));
        // V2.5-87: no focus report reaches the card; the answer check compares this same text.
        for choice in &mut choices {
            choice.label = without_focus_reports(&choice.label);
        }
        Some(Detection {
            kind: item_kind,
            text: without_focus_reports(region),
            choices,
        })
    }
    fn choices(text: &str) -> (Vec<Choice>, usize) {
        let mut choices: Vec<Choice> = vec![];
        let mut cursors = 0;
        // Ticket 991 B4: a prompt numbers its options 1, 2, 3…; a diff or code row above it that reads like one (a
        // wrapped `0..100` → "0" ".100") is no option. Only the last run counted up from 1 is kept; with no option 1 on
        // screen (a scrolled list) every row stays, as before, so a dialog is never missed.
        let rows: Vec<_> = text.lines().filter_map(choice_row).collect();
        let rows = match rows.iter().rposition(|(n, _, _)| *n == "1") {
            Some(start) => {
                let run = rows[start..]
                    .iter()
                    .enumerate()
                    .take_while(|(i, (n, _, _))| n.parse::<usize>().ok() == Some(i + 1))
                    .count();
                &rows[start..start + run]
            }
            None => &rows[..],
        };
        for &(number, label, cursor) in rows {
            cursors += usize::from(cursor);
            let label = label.to_string();
            let low = label.to_lowercase();
            let changes_settings = low.contains("always")
                || low.contains("trust")
                || low.contains("don't ask")
                || low.contains("do not ask")
                || low.contains("remember")
                || low.contains("allow all")
                || low.contains("yes, and")
                || low.contains("permanent")
                || low.contains("never show");
            choices.push(Choice {
                label,
                keys: vec![number.into(), "enter".into()],
                changes_settings,
            });
        }
        (choices, cursors)
    }
}

/// Look 1117 v10 N10-S2-5: Claude's plan approval ("Ready to code?"; the heading scrolls off above a long plan), from
/// the lines right above its options; `normalized` is the screen's words, one space apart, lower case. A choice of
/// Claude's own options, answered as a question.
pub(crate) fn plan_dialog(normalized: &str) -> bool {
    normalized.contains("claude has written up a plan")
        && normalized.contains("would you like to proceed?")
}

/// Two cells on the screen: East Asian wide characters and emoji, as `put` writes them.
fn wide(ch: char) -> bool {
    ('\u{1100}'..='\u{115f}').contains(&ch)
        || ('\u{2e80}'..='\u{a4cf}').contains(&ch)
        || ('\u{ac00}'..='\u{d7a3}').contains(&ch)
        || ch as u32 >= 0x1f000
}

/// Claude Code can draw a side pane (a file, a diff) right of the conversation, behind a `│` bar. What the pane shows
/// is a file's words, never the agent's dialog, so a dialog is read from the conversation column alone. That column
/// ends where the rules of Claude's input box do: both of them (the row over its `❯` row and the first rule under
/// it) are a rule from column 0, 20 or more `─`, with the bar right after it in the same column. Each row is cut at
/// the bar it holds in that column; a row without the bar there (the status line under both columns) stays whole.
/// The cut decides what a card says (a command's end right of it would be hidden), so nothing less cuts: one row of
/// rule characters and a bar that the agent only shows does not, and neither does a box with an option row under it
/// (an earlier prompt in the transcript, as `under_box` reads it). `None` then: the rows are read whole, as before.
/// shortcut: with a dialog in place of the box there are no two rules, so a dialog beside the pane is read with the
/// pane's words in its rows (a card, never a miss); and a pane whose bar is another character, or one that leaves a
/// gap after the rule, is not cut (its rows above the input box are still no dialog, `under_box`). Read the joint
/// here once a recorded frame of the pane exists.
fn conversation(kind: AgentKind, text: &str) -> Option<String> {
    const BAR: char = '\u{2502}';
    if kind != AgentKind::Claude {
        return None;
    }
    let barred = |l: &str| {
        let run = l.chars().take_while(|c| *c == '\u{2500}').count();
        (run >= 20 && l.chars().nth(run) == Some(BAR)).then_some(run)
    };
    let rows: Vec<&str> = text.split('\n').collect();
    let input = rows
        .iter()
        .rposition(|l| l.starts_with('\u{276f}') && choice_row(l).is_none())?;
    let bar = barred(rows[input.checked_sub(1)?])?;
    let below = &rows[input + 1..];
    let under = below.iter().find(|l| l.starts_with('\u{2500}'))?;
    if barred(under) != Some(bar) || below.iter().any(|l| choice_row(l).is_some()) {
        return None;
    }
    // The rule's row holds no wide character, so its bar's column is its character count; other rows may.
    fn cut(l: &str, bar: usize) -> Option<&str> {
        let mut column = 0;
        for (at, c) in l.char_indices() {
            if column >= bar {
                return (column == bar && c == BAR).then(|| l[..at].trim_end());
            }
            column += 1 + usize::from(wide(c));
        }
        None
    }
    Some(
        rows.iter()
            .map(|l| cut(l, bar).unwrap_or(l))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// Codex's composer by its shape (Codex 0.161.0 unframed blank-row separator or 0.174.0+ matching `─` rules), in
/// `rows` (the screen without its blank rows at the end): the `›` row at `at`, no numbered option; its text rows; the
/// closing rule (or blank row); then one or two indented footer rows to the end of the screen, the first
/// `<model> <effort> · <cwd>` (or `? for shortcuts` inside a ruled box before the model row draws). Gives
/// `(inner_rows, footer[0])`. One reading for `sessions::screen::{composer, box_text}` and `under_box`.
pub(crate) fn codex_box<'a>(rows: &[&'a str], at: usize) -> Option<(usize, &'a str)> {
    let below = rows.get(at + 1..)?;
    let rule = |r: &str| !r.is_empty() && r.chars().all(|c| c == '\u{2500}');
    let framed = at > 0
        && rule(rows[at - 1])
        && below
            .iter()
            .find(|r| !r.starts_with("  ") && !r.is_empty())
            .is_some_and(|r| *r == rows[at - 1]);
    let inner = below
        .iter()
        .take_while(|r| r.starts_with("  ") || framed && r.is_empty())
        .count();
    let closed = if framed {
        below.get(inner) == Some(&rows[at - 1])
    } else {
        below.get(inner).is_some_and(|r| r.is_empty())
    };
    let footer = below.get(inner + 1..)?;
    (choice_row(rows[at]).is_none()
        && closed
        && (1..=2).contains(&footer.len())
        && footer
            .iter()
            .all(|r| r.starts_with("  ") && !r.trim().is_empty())
        && (footer[0].contains(" \u{b7} ") || framed && footer[0].trim() == "? for shortcuts"))
        .then(|| (inner, footer[0]))
}

/// A dialog takes the place of the agent's input box, at the bottom of the conversation. So with the box on the
/// screen, the rows down to it are the transcript: text the agent only shows (a diff, tool output, a file, a quoted
/// prompt), never a dialog, whatever its words. The input row is the last row from column 0 that starts with `❯`
/// (Claude) or `›` (Codex) and is no numbered option, with no option row under it. It is the box only by its frame:
/// Claude's right under the rule that opens its box; Codex's with its composer's shape (`codex_box`) and a path at
/// the end of its footer row (`<model> <effort> · <cwd>`: a list's key hints are no path). The rows under it are
/// what is read: from the rule that closes Claude's box (its footer, and anything drawn there), or all of them
/// without that rule. Any other such row is a dialog's own (a cursor row, a question's text field or notes row) or
/// an earlier prompt in the transcript: the whole text is read, as before, so a dialog is never missed.
/// Codex draws some of its own lists over its composer, which stays (its rate-limit question, look 1117 v12): their
/// cursor row is a numbered option from column 0, where Codex draws nothing it only shows (that is indented under
/// its bullet). With such a row over the composer the whole text is read, as before.
/// ponytail: Codex's draft rows under its `›` row are read with its footer (both are indented); find its blank row
/// if a typed draft is ever read as a prompt.
fn under_box(kind: AgentKind, text: &str) -> &str {
    let mark = match kind {
        AgentKind::Claude if vim_box(text) => '>',
        AgentKind::Claude => '\u{276f}',
        AgentKind::Codex => '\u{203a}',
        _ => return text,
    };
    let mut rows = vec![];
    let mut at = 0;
    for line in text.split('\n') {
        rows.push((at, line));
        at += line.len() + 1;
    }
    let Some(input) = rows
        .iter()
        .rposition(|(_, l)| l.starts_with(mark) && choice_row(l).is_none())
    else {
        return text;
    };
    let framed = if kind == AgentKind::Claude {
        input > 0 && rows[input - 1].1.starts_with("\u{2500}\u{2500}")
    } else {
        let lines: Vec<&str> = rows.iter().map(|(_, l)| *l).collect();
        let end = lines.iter().rposition(|l| !l.trim().is_empty());
        codex_box(&lines[..=end.unwrap_or(input)], input).is_some_and(|(_, footer)| {
            footer
                .split(" \u{b7} ")
                .skip(1)
                .any(|part| part.trim_start().starts_with(['~', '/']))
        })
    };
    let below = &rows[input + 1..];
    let own_list = kind == AgentKind::Codex
        && rows[..input].iter().any(|(_, l)| {
            !l.starts_with(' ') && choice_row(l).is_some_and(|(_, _, marked)| marked)
        });
    if !framed || own_list || below.iter().any(|(_, l)| choice_row(l).is_some()) {
        return text;
    }
    let closing = |l: &str| l.chars().count() >= 20 && l.chars().all(|c| c == '\u{2500}');
    below
        .iter()
        .find(|(_, l)| closing(l))
        .or(below.first())
        .map_or("", |(at, _)| &text[*at..])
}

/// Ticket 991 B3/B4: Claude draws its prompt below a full-width rule; the transcript above it (the banner, earlier output,
/// the tool row whose `⏺` blinks every second while it waits) is not the prompt. A decision's text is that region, so a
/// blink neither re-files the item under a new id nor fails the answer's screen check, and the card shows the request.
/// No rule, or no option row below it: the whole screen, as before.
fn prompt_region(kind: AgentKind, text: &str) -> &str {
    if kind == AgentKind::Codex {
        // w10 item 10 (S3): Codex's approval prompt starts at its own question; an earlier approval's line above it
        // ("You approved codex to run … this time") is not part of this request.
        // The first question on the screen, not the last: a command can print a second "Would you like to …" row, and
        // starting there would hide the real command above it.
        return text.find("Would you like to ").map_or(text, |at| {
            &text[text[..at].rfind('\n').map_or(0, |n| n + 1)..]
        });
    }
    if kind != AgentKind::Claude {
        return text;
    }
    // From column 0 only (after one Codex look): Claude indents what the request holds (a command, a heredoc line of
    // the same character), so a rule inside the request cannot move the boundary and hide the lines above it.
    let rule = |l: &str| {
        let t = l.trim_end();
        t.chars().count() >= 20 && t.chars().all(|c| c == '\u{2500}')
    };
    // Byte offset of each line start (`lines` splits on '\n'; the screen's text has no '\r').
    let mut starts = vec![];
    let mut at = 0;
    for line in text.split('\n') {
        starts.push((at, line));
        at += line.len() + 1;
    }
    // Look 11-17 N1: Claude 2.1.326 draws a second rule inside its question dialog, above "4. Chat about this"; the
    // region starts at the last rule with the option list's first row ("1.") below it, else at the last rule.
    let first = |i: usize| {
        starts[i..]
            .iter()
            .any(|(_, l)| choice_row(l).is_some_and(|(n, _, _)| n == "1"))
    };
    let rules: Vec<usize> = (0..starts.len()).filter(|&i| rule(starts[i].1)).collect();
    match rules.iter().rev().find(|&&i| first(i)).or(rules.last()) {
        Some(&i) if starts[i..].iter().any(|(_, l)| choice_row(l).is_some()) => {
            &text[starts[i].0..]
        }
        _ => text,
    }
}

/// V2.5-87: drops the terminal's focus reports, as a tty echoes them (`^[[I` focus-in, `^[[O` focus-out: sent while the
/// agent is not reading raw input, they land on its screen as text) and raw. Nothing else: any other caret text is part
/// of what the agent shows (a command's `^[[:alpha:]]`), and the card must not hide it (review r1 MUST-1).
fn without_focus_reports(text: &str) -> String {
    ["^[[I", "^[[O", "\x1b[I", "\x1b[O"]
        .iter()
        .fold(text.to_string(), |t, report| t.replace(report, ""))
}

/// A bare `>` also marks choices and quoted text. Require the input rule and a Vim indicator.
pub(crate) fn vim_box(text: &str) -> bool {
    let mut lines = text.lines().rev();
    let mut vim = false;
    while let Some(row) = lines.next() {
        if row.starts_with('❯') || choice_row(row).is_some() {
            return false;
        }
        if row.starts_with('>') {
            return vim && lines.next().is_some_and(|r| r.starts_with("──"));
        }
        vim |= ["-- INSERT --", "-- NORMAL --", "-- VISUAL --"]
            .iter()
            .any(|m| row.trim_start().starts_with(m));
    }
    false
}
/// The marks a choice row may start with (cursor or radio).
pub(crate) const CHOICE_MARKS: [char; 5] = ['❯', '›', '>', '○', '●'];
/// Claude Code 2.1.326 asks about every `--add-dir` folder when a session starts ("Adding a new directory: <path> ...
/// No, exit / Yes, add it" or Claude 2.1.337's "No, start without it / Yes, add it", cursor on No). When `text` is
/// that question about exactly `folder`, the row the cursor is on: `false` on No, `true` on "Yes, add it". The terminal wraps a long path
/// onto the next rows: the rows between the heading and the next sentence, each without its indent, are the path, and
/// they must be `folder` to the letter (a space inside a row is the path's own).
pub fn add_dir_question(text: &str, folder: &std::path::Path) -> Option<bool> {
    if add_dir_folder(text)? != folder.to_string_lossy() {
        return None;
    }
    cursor_on_yes(text, "Yes, add it")
}

/// Look 11-17 C7: Claude's folder-trust question ("Accessing workspace: <path> ... Quick safety check: Is this a project
/// you created or one you trust? ... No, exit / Yes, I trust this folder", the cursor on No), read as `add_dir_question`.
pub fn trust_question(text: &str, folder: &std::path::Path) -> Option<bool> {
    if trust_folder(text)? != folder.to_string_lossy() {
        return None;
    }
    cursor_on_yes(text, "Yes, I trust this folder")
}

/// The folder Claude's trust question names, once drawn as far as the sentence after the path.
pub fn trust_folder(text: &str) -> Option<String> {
    let after = text.rsplit_once("Accessing workspace:")?.1;
    Some(
        after
            .split_once("Quick safety check")?
            .0
            .lines()
            .map(str::trim)
            .collect(),
    )
}

/// w25-m: Claude 2.1.328 draws its start questions (folder trust, "Adding a new directory") short below 30 rows; cut
/// off, they take only "No" and end in this hint ("To trust this folder, first make the window taller", "To add it, ...").
const CUT_OFF: &str = "first make the window taller";
/// The screen shows that hint: a start question no key may answer until the window is taller.
pub fn cut_off(text: &str) -> bool {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .contains(CUT_OFF)
}

/// Ticket 1192: a start question is the live screen only when its own rows end it: below its last block of option rows
/// come only key-footer rows, and that block has at least two rows, one led by the cursor (Codex's `›` too). A diff row
/// starts with its line number, so it is never an option row; an agent at work ends the screen with its own footer and
/// input box. A question cut off by a short window ends with its hint (`cut_off`).
fn live_start(text: &str) -> bool {
    let text = without_focus_reports(text);
    // A tty echoes keys typed while the question waits (an arrow, a focus report: `^[[A`) below it: input, not the
    // agent's output.
    let rows: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.contains("^["))
        .collect();
    // The hint wraps in a narrow window: its last rows, read as one.
    if cut_off(&rows[rows.len().saturating_sub(3)..].join(" ")) {
        return true;
    }
    // Claude's "Enter to confirm · Esc to cancel" (split over two rows when narrow), Codex's "enter continue · esc quit";
    // never an agent's working footer ("esc to interrupt").
    let footer = |l: &&str| {
        let l = l.to_lowercase();
        !l.contains("esc to interrupt")
            && (l.contains("enter to confirm")
                || l.contains("esc")
                    && ["cancel", "exit", "quit", "enter", "disable"]
                        .iter()
                        .any(|w| l.contains(w)))
    };
    let option = |l: &&str| {
        l.starts_with(CHOICE_MARKS)
            || choice_row(l).is_some()
            || START_NO.contains(l)
            || START_LABELS.contains(l)
    };
    let end = rows.iter().rposition(|l| !footer(l)).map_or(0, |i| i + 1);
    let start = rows[..end]
        .iter()
        .rposition(|l| !option(l))
        .map_or(0, |i| i + 1);
    end - start >= 2 && rows[start..end].iter().any(|l| l.starts_with(CHOICE_MARKS))
}

/// A start dialog other than folder trust that waits for the user before the session starts: Claude's theme picker,
/// sign-in question and security notes, Codex's sign-in and update screens. Each is read by its heading row and rows of
/// its own below it (a numbered option, its hint), each a whole row: words inside a row of a diff or of code, or a
/// heading quoted without its dialog, are no start dialog. `detect_in` reads it only before the start is over.
///
/// The dialog's rows from its heading to its last whole row (`end`), the card's text: what is drawn above it (Codex's
/// animated logo) or after it (Claude draws its screens in pieces) never changes the card, so it keeps one id.
fn start_dialog(text: &str) -> Option<&str> {
    let rows: Vec<(usize, &str)> = text
        .split('\n')
        .scan(0, |at, l| {
            let row = (*at, l);
            *at += l.len() + 1;
            Some(row)
        })
        .collect();
    let has = |row: &str, want: Row| match want {
        Row::Is(r) => row.trim().eq_ignore_ascii_case(r),
        Row::Starts(r) => row.trim().starts_with(r),
        Row::Option(r) => {
            choice_row(row).is_some_and(|(_, label, _)| label.trim_start().starts_with(r))
        }
    };
    let enter = Row::Is("Press enter to continue");
    let theme = Row::Is("To change this later, run /theme");
    [
        (
            Row::Is("Choose the text style that looks best with your terminal"),
            theme,
            theme,
        ),
        (
            Row::Is("Select login method:"),
            Row::Option("Claude account with subscription"),
            Row::Is("Select login method:"),
        ),
        (
            Row::Is("Security notes:"),
            Row::Option("Claude can make mistakes."),
            enter,
        ),
        (
            Row::Starts("Welcome to Codex"),
            Row::Option("Sign in with ChatGPT"),
            enter,
        ),
        (
            Row::Starts("\u{2728} Update available!"),
            Row::Option("Update now"),
            enter,
        ),
    ]
    .into_iter()
    .find_map(|(heading, own, end)| {
        let top = rows.iter().position(|(_, l)| has(l, heading))?;
        rows[top..].iter().any(|(_, l)| has(l, own)).then_some(())?;
        let (at, last) = rows[top..].iter().find(|(_, l)| has(l, end))?;
        Some(&text[rows[top].0..at + last.len()])
    })
}
#[derive(Clone, Copy)]
enum Row {
    Is(&'static str),
    Starts(&'static str),
    Option(&'static str),
}

/// w25-s: a start question's "No" row ("No, exit" / "No, start without it") is still on the screen, read across rows a narrow window split: the question
/// waits even where the core cannot read it.
pub fn start_question_left(text: &str) -> bool {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    START_NO.iter().any(|no| flat.contains(no))
}

/// The row the cursor is on in a `START_NO` ("No, exit" or "No, start without it") / `yes` start question: `false` on
/// No, `true` on Yes. The last such rows: an answered question above can still be on the screen (look 11-17 v4 N1).
fn cursor_on_yes(text: &str, yes: &str) -> Option<bool> {
    let last_no = text
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| START_NO.iter().any(|no| l.ends_with(no)))?;
    let last_yes = text
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.ends_with(yes))?;
    let cursor = |l: &str| l.starts_with('\u{276f}');
    match (cursor(last_no), cursor(last_yes)) {
        (true, false) => Some(false),
        (false, true) => Some(true),
        _ => None,
    }
}

/// The folder Claude's "Adding a new directory" question names, once the question is drawn as far as the sentence
/// after the path; `None` before that (the first rows of the question arrive in a read of their own).
pub fn add_dir_folder(text: &str) -> Option<String> {
    let after = text.rsplit_once("Adding a new directory:")?.1;
    Some(
        after
            .split_once("This session")?
            .0
            .lines()
            .map(str::trim)
            .collect(),
    )
}

/// The screen shows Claude's input box and no start question: the start is over. From then on the screen can hold
/// what an agent printed, so the core answers no start question after it.
pub fn past_start(text: &str) -> bool {
    !START_NO.iter().any(|no| text.contains(no))
        && (vim_box(text)
            || text
                .lines()
                .any(|l| l.starts_with('❯') && choice_row(l).is_none()))
}

/// Number, label and presence of a mark for N. or N) choices. Allow wrapped labels,
/// but exclude decimals and percentages such as 45.2% in a status row.
pub(crate) fn choice_row(line: &str) -> Option<(&str, &str, bool)> {
    let bare = line.trim_start();
    let rest = bare.trim_start_matches(|c: char| c.is_whitespace() || CHOICE_MARKS.contains(&c));
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    let label = rest[digits..].strip_prefix(['.', ')'])?;
    (digits > 0 && !label.starts_with(|c: char| c.is_ascii_digit() || c == '%'))
        .then(|| (&rest[..digits], label.trim(), bare.len() != rest.len()))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "screen_tests.rs"]
mod extra_tests;
