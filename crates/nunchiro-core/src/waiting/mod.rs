//! Read-only adapters for current terminal and transcript turn state.
pub mod screen;
mod start;
pub mod transcript;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
pub struct Observer {
    pub screen: screen::Screen,
    pub output_offset: u64,
    // v1a-19 r2: the last pass left output unfed, so `screen` (and the screen queue item) is not current.
    pub behind: bool,
    pub transcript: Option<PathBuf>,
    pub ran: Option<(String, Option<String>)>,
    pub next_search: Instant,
    /// Ticket 501: the wait before the next search for a transcript not found yet.
    pub search_wait: Duration,
    /// When the last search was planned: a hook never brings the next one closer than `SEARCH_FIRST` after it.
    pub searched_at: Option<Instant>,
    /// Set by a new start: the core may answer Claude's question about the session's own artifact folder
    /// (`screen::add_dir_question`). Cleared by the answer or by Claude's input box (the start is over), never by the time
    /// (look 11-17 v3 P2: a trust question answered after a minute was followed by that question): nothing an agent
    /// prints later can make the core press a key. The instant is when the start began.
    pub own_folder: Option<Instant>,
    /// When the core last moved the cursor on that question: a second chunk of the same screen does not move it again.
    pub own_folder_key: Option<Instant>,
    /// w10 item 12: since when the start question the core answers itself is on the screen. Past `OWN_GIVE_UP` the core
    /// stops answering it and it shows as a card; while it waits the observer reads the screen even with no new output
    /// (`recheck`), so a key Claude did not take is pressed again.
    pub own_folder_since: Option<Instant>,
    /// Ticket 1190: the folder the owner trusted with a click on the trust question's card. The core answers that
    /// question about exactly this folder as it answers its own (Down, then Enter once the screen shows the cursor on
    /// Yes); cleared with `own_folder`, by the Enter, or when the core gives up (the card comes back).
    pub trusted: Option<PathBuf>,
    pub recheck: bool,
    /// Seventh look (B S1-1): the screen as the agent last drew it, kept when a resize blanks `screen`, and since when.
    /// An agent that draws nothing after the resize (no SIGWINCH reached it, or it saw no change) leaves the terminal
    /// showing this: `Sessions::tick` puts it back once the redraw's time is over.
    pub unredrawn: Option<(screen::Screen, Instant)>,
    /// Set when a core took this running session over, until the agent has drawn its whole screen again.
    pub redraw: Option<Redraw>,
    /// Look 11-17 v5 item 1: when the tick last looked for a question on an unchanged screen with no card for it.
    pub reread: Option<Instant>,
    /// L6-3: last `(pty_end, checked_at)` when the ended-agent marker file was probed without seeing a marker.
    pub marker_check: Option<(u64, Instant)>,
    /// Set when the core writes an interrupt key (Esc, Ctrl+C) to a Claude. Claude 2.1.326 fires no hook and may write
    /// no record when a turn is interrupted, so its input box back with no "esc to interrupt" footer is the only sign
    /// the turn ended (look 11-17 N0).
    pub interrupted: Option<Interrupt>,
    /// When the user last sent keys or text to the session (`Sessions::user_input`): an agent end soon after is his.
    pub user_input: Option<Instant>,
    /// This core marked a scheduled run on the session (`Sessions::scheduled_run`) and has not looked at it since.
    pub new_run: bool,
    /// The stopped commands that went back to the agent in this turn.
    pub(crate) returns: crate::outward::Returns,
    /// Look 1117 v12 N12-S2-3: since when the screen has shown that box with no working footer, frame after frame. Only
    /// a box that stays a second ends the turn: a Claude that goes on after a hook's deny (it did not honour the deny's
    /// `interrupt`) draws its box for a frame between the dialog and its next step, and the deny's instruction was
    /// typed into that running turn and lost.
    pub at_box: Option<Instant>,
    /// Look 11-17 v3 P1: a new Claude start whose input box has not shown yet (its startup questions may still come).
    /// Ended by the box, by the session's first hook after SessionStart (a turn's hooks run after the startup questions;
    /// SessionStart fires before the box is drawn, look 11-17 v8 N1), or by `STARTUP_QUIET` with
    /// no question on the screen (`quiet_since`), so a box this build cannot read never holds a first message for ever.
    pub before_box: bool,
    /// Since when the screen of a starting session shows no question; `None` while one shows, and until its first output
    /// (w10 item 2: many seats starting under load draw their first screen late; the quiet time counts from it).
    pub quiet_since: Option<Instant>,
    /// When a new start began, until its first output: a session that never draws anything ends its start after
    /// `STARTUP_SILENT`.
    pub silent_since: Option<Instant>,
    /// A Codex start in a folder its `config.toml` does not list as trusted (`codex_sandbox::listed`): its folder
    /// question may still come, so no queued send and no terminal report goes before the start's end (`start_holds`).
    /// Ended for good by the first hook after SessionStart (a turn's hooks run after the start questions) or by the
    /// quiet time (`send_ready`).
    /// shortcut: false after a core restart, so a send queued for a Codex that the core restarted under in its first
    /// seconds is not held; save the mark with the row if that case is seen.
    pub unlisted: bool,
    /// The turns finished before this start (a resume keeps the count): only later ones say that the start is over
    /// (`send_ready`).
    /// shortcut: 0 after a core restart, as `unlisted`.
    pub start_seq: u64,
    /// Look 11-17 v3 P3: the core interrupted this Claude; the next submit clears its input box first (an early Stop puts
    /// the stopped prompt back there, and the follow-up was glued after it).
    pub clear_box: bool,
    /// Look 11-17 v3 P5: this core has read a permission-mode footer on this session's screen.
    pub footer_seen: bool,
    /// The last footer that named a mode or a part of one named Claude's `dontAsk`. Only in memory: a core that starts
    /// again does not know it until it reads the footer.
    pub dont_ask: bool,
    /// The mode that the agent runs in now: Claude's last footer, or the higher of an ACP agent's last report and the mode
    /// in which the core answers for it. None when that names no mode of the core, `dontAsk` too, before the first one, and
    /// while `mode_key` is set. Only in memory.
    pub mode: Option<crate::api::PermissionChoice>,
    /// A key that changes the mode was written at this end of the output, and since when the agent has drawn after it.
    pub mode_key: Option<(u64, Option<Instant>)>,
    /// Ticket 1010: Claude's fast mode pause notice on the last screen read (`claude_modes::fast_read`): one that stays
    /// up is read once.
    pub fast_notice: Option<String>,
    /// Idle CPU: set once the agent itself told its session id, which ends the Codex identity watch (`identity::watch`).
    pub identified: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
/// The full redraw a new core asks of a session it took over. An agent writes only the lines that change and its holder
/// keeps the newest `REPLAY_BYTES` of output, so the screen read from those can lack the input box. Only another size
/// makes the agent draw everything: one row less, then its own size again (`send::redraw_taken_over`).
pub struct Redraw {
    /// The size (cols, rows) the terminal gets back: its own, or one a window asked for and the holder left unanswered.
    pub size: (u16, u16),
    /// When the last resize was made; `None` before the first.
    pub asked: Option<Instant>,
    /// The resizes made so far, also those that failed.
    pub tries: u8,
    /// The terminal has its own size again.
    pub back: bool,
    /// A card waits on this session: its question stays as it is, and the redraw comes after it.
    pub card: bool,
    /// The last look left output unread.
    pub unread: bool,
}
impl Redraw {
    /// `None` for a kind whose input box the core does not read, or a size it cannot read or `Pty::resize` refuses.
    pub(crate) fn of(kind: crate::api::AgentKind, size: Option<(u16, u16)>) -> Option<Self> {
        use crate::api::AgentKind::{Claude, Codex};
        let size = size.filter(|s| matches!(s, (1..=500, 2..=300)))?;
        matches!(kind, Claude | Codex).then_some(Self {
            size,
            asked: None,
            tries: 0,
            back: false,
            card: false,
            unread: false,
        })
    }
}
/// How long an agent may take to draw its input box after one of these resizes.
pub(crate) const REDRAW_WAIT: Duration = Duration::from_secs(5);
/// The redraw is given up after this many resizes, so 20 s after the first at the latest.
pub(crate) const REDRAW_TRIES: u8 = 4;
/// An interrupt key the core wrote: the screen may end the turn it stopped, and no other.
pub struct Interrupt {
    until: Instant,
    /// When the key was written (epoch ms): a prompt submitted from then on is another turn.
    at: u64,
    /// The session's finished turns then: one more, and the stopped turn is over.
    finished: u64,
}
impl Interrupt {
    pub(crate) fn new(finished: u64) -> Self {
        Self {
            until: Instant::now() + Duration::from_secs(30),
            at: crate::queue::now_ms(),
            finished,
        }
    }
}
/// Ticket 501: a Codex search walks the whole sessions folder. The first waits are short (a new session writes its
/// transcript within a turn); each search doubles the wait, up to `SEARCH_MAX`. A found transcript is not searched for
/// again, so only searches that find nothing ever wait long.
/// Look 11-17 v3 P1: how long a starting session's screen shows no question before its start counts as over.
pub(crate) const STARTUP_QUIET: Duration = Duration::from_secs(20);
/// w10 item 12: how long the core keeps answering one of Claude's start questions itself before it is a card.
pub(crate) const OWN_GIVE_UP: Duration = Duration::from_secs(10);
/// w10 item 2: a start that has drawn nothing at all for 120 s is over too (a held first message is not kept for
/// ever; a real Claude draws its first screen in seconds, a loaded machine in well under two minutes).
pub(crate) const STARTUP_SILENT: Duration = Duration::from_secs(120);
/// `STARTUP_QUIET`, or the override of a test run: the web specs' fake agent draws no input box, so every first message
/// there would wait the whole quiet time (NUNCHIRO_STARTUP_QUIET_MS, as NUNCHIRO_SETTLE_MS shortens the settle time).
pub(crate) fn startup_quiet() -> Duration {
    static QUIET: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *QUIET.get_or_init(|| {
        std::env::var("NUNCHIRO_STARTUP_QUIET_MS")
            .ok()
            .and_then(|ms| ms.parse().ok())
            .map_or(STARTUP_QUIET, Duration::from_millis)
    })
}
pub(crate) const SEARCH_FIRST: Duration = Duration::from_millis(500);
pub(crate) const SEARCH_MAX: Duration = Duration::from_secs(30);
impl Default for Observer {
    fn default() -> Self {
        Self {
            screen: screen::Screen::new(160, 50),
            output_offset: 0,
            behind: false,
            transcript: None,
            ran: None,
            next_search: Instant::now(),
            search_wait: SEARCH_FIRST,
            searched_at: None,
            own_folder: None,
            own_folder_key: None,
            own_folder_since: None,
            trusted: None,
            recheck: false,
            unredrawn: None,
            redraw: None,
            reread: None,
            marker_check: None,
            interrupted: None,
            user_input: None,
            new_run: false,
            returns: Default::default(),
            at_box: None,
            before_box: false,
            quiet_since: None,
            silent_since: None,
            unlisted: false,
            start_seq: 0,
            clear_box: false,
            footer_seen: false,
            dont_ask: false,
            mode: None,
            mode_key: None,
            fast_notice: None,
            identified: Default::default(),
        }
    }
}
impl Observer {
    /// `screen` is not what the terminal shows while output is `unread` or the redraw after a takeover is not done.
    pub(crate) fn read_to(&mut self, unread: bool) {
        self.behind = unread || self.redraw.as_ref().is_some_and(|r| !r.card);
        if let Some(redraw) = &mut self.redraw {
            redraw.unread = unread;
        }
    }
    /// Whether that redraw is the only reason why the screen is not current.
    pub(crate) fn only_redraws(&self) -> bool {
        self.redraw.as_ref().is_some_and(|r| !r.unread)
    }
    /// CHAT-PERMCHIP: a new Claude start whose input box has not shown yet, until the quiet or the silent time ends it.
    pub(crate) fn starting(&self) -> bool {
        self.before_box
            && self
                .quiet_since
                .is_none_or(|t| t.elapsed() < startup_quiet())
            && self
                .silent_since
                .is_none_or(|t| t.elapsed() < STARTUP_SILENT)
    }
    /// A Codex start that may still ask its folder question is not over: Codex 0.161 draws its input box first, and a
    /// brief pasted there got its Enter on the question drawn after it. Over with the first hook after SessionStart
    /// (`unlisted` goes) or `STARTUP_QUIET` with no question on the screen. Not with `Screen::started`: its input box
    /// after a start dialog means only that a sign-in or update screen was read (the folder question comes after it),
    /// and its "esc to interrupt" is any text on the screen.
    pub(crate) fn start_holds(&self) -> bool {
        self.unlisted
            && self
                .quiet_since
                .is_none_or(|t| t.elapsed() < startup_quiet())
    }
    /// Idle CPU: the agent told its session id; the Codex identity watch ends.
    pub(crate) fn identify(&self) {
        self.identified
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    /// Whether a search for the transcript is due at `now`; when it is, the next one is set `search_wait` later and
    /// the wait after it doubles. Here, not after the search: the observer drops a search that found nothing without
    /// coming back to the registry.
    pub(crate) fn search_due(&mut self, now: Instant) -> bool {
        if now < self.next_search {
            return false;
        }
        self.next_search = now + self.search_wait;
        self.searched_at = Some(now);
        self.search_wait = (self.search_wait * 2).min(SEARCH_MAX);
        true
    }
    /// A hook of this session: its agent is working, and a main prompt may be a new turn.
    pub(crate) fn hooked(&mut self, event: &str, payload: &serde_json::Value) {
        // Ticket 501: the agent is working, so a transcript not found yet may exist now.
        self.search_soon(Instant::now());
        if event == "UserPromptSubmit" && payload["agent_id"].as_str().is_none_or(str::is_empty) {
            let created = payload["nunchiro_created"].as_u64();
            self.prompted(created.unwrap_or_else(crate::queue::now_ms));
        }
    }
    /// The prompts among new transcript records, each at the time its record was written.
    pub(crate) fn read_prompts(
        &mut self,
        kind: crate::api::AgentKind,
        records: &[serde_json::Value],
    ) {
        if self.interrupted.is_none() {
            return;
        }
        for (event, payload) in records.iter().flat_map(|r| transcript::events(kind, r)) {
            if event == "UserPromptSubmit"
                && let Some(at) = payload["at"].as_u64()
            {
                self.prompted(at);
            }
        }
    }
    /// A main prompt submitted at `at` (epoch ms). From the key on it is a new turn, also when the stopped one ended
    /// with no hook and no record; one from before the key (its hook came late) is the turn the key stops.
    fn prompted(&mut self, at: u64) {
        if self.interrupted.as_ref().is_some_and(|i| at >= i.at) {
            self.drop_interrupt();
        }
    }
    /// The mark goes when its time is over or its turn has ended (`finished`: the session's count now).
    pub(crate) fn expire_interrupt(&mut self, now: Instant, finished: u64) {
        if self
            .interrupted
            .as_ref()
            .is_some_and(|i| now >= i.until || finished != i.finished)
        {
            self.drop_interrupt();
        }
    }
    fn drop_interrupt(&mut self) {
        (self.interrupted, self.at_box) = (None, None);
    }
    /// The agent did something (a hook): its transcript may exist now, so search at the next tick, but never sooner
    /// than `SEARCH_FIRST` after the last search (security r1: a hook flood would otherwise walk at the tick rate).
    pub(crate) fn search_soon(&mut self, now: Instant) {
        self.search_wait = SEARCH_FIRST;
        let soon = self
            .searched_at
            .map_or(now, |at| now.max(at + SEARCH_FIRST));
        self.next_search = self.next_search.min(soon);
    }
}

/// Immutable read plan; discovery and transcript I/O run outside the registry lock.
pub(crate) struct TranscriptJob {
    pub session: crate::api::Session,
    pub path: Option<PathBuf>,
    pub key: String,
    pub offset: u64,
    pub discarding: bool,
}
impl TranscriptJob {
    pub fn read(&self) -> (Option<PathBuf>, Result<Option<transcript::Batch>, String>) {
        let path = self
            .path
            .clone()
            .or_else(|| transcript::locate(&self.session));
        let result = match &path {
            Some(path) => transcript::read_session_batch(
                &self.session,
                path,
                &self.key,
                self.offset,
                self.discarding,
            ),
            None => Ok(None),
        };
        (path, result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ticket 501: a Codex session whose transcript is never found, ticked every 50 ms for 60 s as the core's registry
    /// tick does: each due search walks `~/.codex/sessions`. Was 120 walks a minute (every 500 ms).
    #[test]
    fn a_missing_transcript_is_searched_less_often() {
        let mut o = Observer::default();
        let start = Instant::now();
        o.next_search = start;
        let walks = |o: &mut Observer, from: Duration, to: Duration| {
            let mut n = 0;
            let mut t = from;
            while t < to {
                if o.search_due(start + t) {
                    n += 1;
                }
                t += Duration::from_millis(50);
            }
            n
        };
        let minute = walks(&mut o, Duration::ZERO, Duration::from_secs(60));
        // 0, 0.5, 1.5, 3.5, 7.5, 15.5, 31.5, then every 30 s: 7 walks in the first minute.
        assert!(minute <= 8, "{minute} walks in a minute");
        assert_eq!(o.search_wait, SEARCH_MAX);
        let next = walks(&mut o, Duration::from_secs(60), Duration::from_secs(120));
        assert!(next <= 2, "{next} walks in the second minute");
        // Security r1: a hook flood (one per 50 ms tick) never searches more than once per `SEARCH_FIRST`.
        let mut flood = 0;
        let mut t = Duration::from_secs(120);
        while t < Duration::from_secs(130) {
            o.search_soon(start + t);
            if o.search_due(start + t) {
                flood += 1;
            }
            t += Duration::from_millis(50);
        }
        assert!(flood <= 20, "{flood} searches in 10 s of hooks");
        // A hook resets it: searched again at once, then soon.
        let later = start + Duration::from_secs(200);
        o.search_soon(later);
        assert_eq!(o.search_wait, SEARCH_FIRST);
        assert!(o.search_due(later));
    }
}
