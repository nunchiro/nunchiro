//! Non-snapshot WebSocket event pushes for connected window loops.
use super::{browser, deadline::Deadline};
use std::path::Path;
use tungstenite::Message;

pub(super) struct PushState {
    room_since: u64,
    last_browser: String,
    last_wait: Option<u64>,
    tree_seq: u64,
}

impl PushState {
    pub(super) fn new() -> Self {
        Self {
            room_since: crate::events::read(None, |_| false).1,
            last_browser: String::new(),
            last_wait: None,
            tree_seq: crate::tree::current_seq(),
        }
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
        let schedules = |e: &crate::events::Event| e.kind == "schedules_changed";
        let (events, latest, gap) = crate::events::read(Some(self.room_since), |e| {
            e.kind.starts_with("room_") || schedules(e)
        });
        if gap || events.iter().any(|e| !schedules(e)) {
            ws.send(Message::Text(r#"{"event":"room"}"#.into()))
                .map_err(|e| e.to_string())?;
        }
        if gap || events.iter().any(schedules) {
            ws.send(Message::Text(r#"{"event":"schedules"}"#.into()))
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
