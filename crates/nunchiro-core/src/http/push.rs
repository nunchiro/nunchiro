//! WebSocket event pushes for connected window loops.
use super::{
    Reply, browser,
    deadline::{CLOCKS_ALONE_EVERY, Deadline},
    hide_held_questions, snapshot_event,
};
use crate::api::Session;
use std::{path::Path, time::Instant};
use tungstenite::Message;

pub(super) struct PushState {
    room_since: u64,
    last_browser: String,
    last_wait: Option<u64>,
    tree_seq: u64,
    peer_projects: u64,
    /// The last snapshot sent, without its clocks (each session's `last_activity`), and those.
    last_snapshot: String,
    last_clocks: Vec<u64>,
    clocks_due: Instant,
}

pub(super) fn push_snapshot(
    ws: &mut tungstenite::WebSocket<Deadline>,
    push: &mut PushState,
    peer_decisions: &[crate::machines::projects::WindowDecisions],
    snapshot: Reply,
    own_window: Option<&Path>,
    question_due: &mut Option<Instant>,
) -> Result<(), String> {
    let Reply::Snapshot {
        mut sessions,
        board_decisions,
        owner_decisions,
        mut asks,
        keep_awake_held,
        ..
    } = snapshot
    else {
        return Ok(());
    };
    // The snapshot was built for this connection's device (`Sessions::snapshot`).
    *question_due = hide_held_questions(&mut sessions, &mut asks);
    push.flush_snapshot(ws, &mut sessions, |sessions| {
        snapshot_event(
            sessions,
            &board_decisions,
            &owner_decisions,
            &asks,
            peer_decisions,
            keep_awake_held,
            own_window,
        )
    })
}

impl PushState {
    pub(super) fn new() -> Self {
        Self {
            room_since: crate::events::read(None, |_| false).1,
            last_browser: String::new(),
            last_wait: None,
            tree_seq: crate::tree::current_seq(),
            peer_projects: crate::machines::projects::revision(),
            last_snapshot: String::new(),
            last_clocks: vec![],
            clocks_due: Instant::now(),
        }
    }

    /// Pushes the snapshot `event` makes of `sessions` when it changed; a change of the clocks alone waits
    /// (`CLOCKS_ALONE_EVERY`).
    pub(super) fn flush_snapshot(
        &mut self,
        ws: &mut tungstenite::WebSocket<Deadline>,
        sessions: &mut [Session],
        event: impl Fn(&[Session]) -> Result<String, String>,
    ) -> Result<(), String> {
        let clocks: Vec<u64> = sessions
            .iter_mut()
            .map(|s| std::mem::take(&mut s.attention.last_activity))
            .collect();
        let without_clocks = event(sessions);
        for (s, at) in sessions.iter_mut().zip(&clocks) {
            s.attention.last_activity = *at;
        }
        let without_clocks = without_clocks?;
        if without_clocks == self.last_snapshot
            && (clocks == self.last_clocks || Instant::now() < self.clocks_due)
        {
            return Ok(());
        }
        ws.send(Message::Text(event(sessions)?.into()))
            .map_err(|e| e.to_string())?;
        (self.last_snapshot, self.last_clocks) = (without_clocks, clocks);
        self.clocks_due = Instant::now() + CLOCKS_ALONE_EVERY;
        Ok(())
    }

    /// Pushes a live `tree` event immediately whenever `tree.toml` changes for `home`.
    /// Paired-browser connections receive `tree` pushes too because `TreeGet` is `Br::Watch`
    /// (`OWNER_FWD_WATCH_IDLE` in `access/table.rs`). Feed connections (`layout_feed: true`)
    /// read chat only and skip tree updates.
    pub(super) fn flush_tree(
        &mut self,
        ws: &mut tungstenite::WebSocket<Deadline>,
        home: &Path,
        feed: bool,
    ) -> Result<(), String> {
        if feed {
            return Ok(());
        }
        if let Some(event) = crate::tree::next_event(home, &mut self.tree_seq) {
            ws.send(Message::Text(event.into()))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Pushes owner-window-only events (`room`, `schedules`, `browser`, `memory_wait`).
    pub(super) fn flush_owner_events(
        &mut self,
        ws: &mut tungstenite::WebSocket<Deadline>,
        browsers: &browser::Browser,
        is_owner: bool,
        feed: bool,
    ) -> Result<(), String> {
        if !is_owner || feed {
            return Ok(());
        }
        let revision = crate::machines::projects::revision();
        if self.peer_projects != revision {
            ws.send(Message::Text(r#"{"event":"peer_projects"}"#.into()))
                .map_err(|e| e.to_string())?;
            self.peer_projects = revision;
        }
        let schedules = |e: &crate::events::Event| e.kind == "schedules_changed";
        let tasks = |e: &crate::events::Event| e.kind == "tasks";
        let (events, latest, gap) = crate::events::read(Some(self.room_since), |e| {
            e.kind.starts_with("room_") || schedules(e) || tasks(e)
        });
        if gap || events.iter().any(|e| e.kind.starts_with("room_")) {
            ws.send(Message::Text(r#"{"event":"room"}"#.into()))
                .map_err(|e| e.to_string())?;
        }
        if gap || events.iter().any(schedules) {
            ws.send(Message::Text(r#"{"event":"schedules"}"#.into()))
                .map_err(|e| e.to_string())?;
        }
        if gap || events.iter().any(tasks) {
            ws.send(Message::Text(r#"{"event":"tasks"}"#.into()))
                .map_err(|e| e.to_string())?;
        }
        self.room_since = latest;
        let event = browsers.event().to_string();
        if event != self.last_browser {
            ws.send(Message::Text(event.clone().into()))
                .map_err(|e| e.to_string())?;
            self.last_browser = event;
        }
        let version = crate::pressure::version();
        if Some(version) != self.last_wait {
            ws.send(Message::Text(crate::pressure::event().into()))
                .map_err(|e| e.to_string())?;
            self.last_wait = Some(version);
        }
        Ok(())
    }
}
