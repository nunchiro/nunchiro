//! Only the current prompt's last complete assistant reply can reach a Lead.
use super::{Acp, EVENT_MAX, Queue, Session, Value, is_truncated, json};

impl Acp {
    /// Sends the user's prompt as one turn.
    pub fn prompt(&mut self, meta: &Session, queue: &mut Queue, text: &str) -> Result<(), String> {
        self.expire_mode_timeout();
        self.release()?;
        let session = self.session.clone().ok_or("agent is starting")?;
        self.flush();
        self.push(json!({"kind":"turn","turn_id":null,"state":"started"}));
        self.push(json!({"kind":"message","role":"user","text":text}));
        let scoped = crate::library::project::acp_prompt(&self.home, meta, text, !self.scope_sent)?;
        let prompt_id = self.client.prompt(&session, &scoped)?;
        self.scope_sent = true;
        self.prompt_id = prompt_id;
        self.wake_reply = Some(String::new());
        self.prompting = true;
        self.modes.asked_again = false;
        self.ended = false;
        queue.acp_turn(&meta.id, true)
    }

    /// The reader tags updates before queueing them. Replay and idle updates can arrive here
    /// during the next prompt. Usage and other metadata can separate chunks of one reply.
    pub(super) fn collect_reply(&mut self, prompt: u64, update: &Value) {
        if prompt == 0 || prompt != self.prompt_id {
            return;
        }
        let Some(reply) = &mut self.wake_reply else {
            return;
        };
        match update["sessionUpdate"].as_str() {
            Some("tool_call" | "user_message_chunk" | "agent_thought_chunk") => reply.clear(),
            Some("agent_message_chunk") => {
                let content = &update["content"];
                if content["type"] == "text"
                    && let Some(text) = content["text"].as_str()
                    && !is_truncated(update)
                    && !is_truncated(content)
                    && reply.len() + text.len() <= EVENT_MAX
                {
                    reply.push_str(text);
                } else {
                    // A missing piece might hide a secret. Never quote a prefix or a later tail.
                    self.wake_reply = None;
                }
            }
            _ => {}
        }
    }
}
