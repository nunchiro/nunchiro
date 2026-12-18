//! Stream JSON replies to unix socket clients without buffering whole snapshots on the heap.
use serde::Serialize;
use std::io::{BufWriter, Write};

pub(super) enum WriteError {
    Encode(String),
    Io(String),
}

pub(super) fn write<T: Serialize>(
    stream: &mut impl Write,
    response: &Result<T, String>,
    redact: Option<&str>,
) -> Result<(), WriteError> {
    if let Some(token) = redact {
        let bytes = serde_json::to_vec(response).map_err(|e| WriteError::Encode(e.to_string()))?;
        let mut bytes = String::from_utf8_lossy(&bytes)
            .replace(token, "[redacted]")
            .into_bytes();
        bytes.push(b'\n');
        return stream
            .write_all(&bytes)
            .map_err(|e| WriteError::Io(e.to_string()));
    }
    let mut out = BufWriter::with_capacity(8192, stream);
    serde_json::to_writer(&mut out, response).map_err(|e| {
        if e.is_io() {
            WriteError::Io(e.to_string())
        } else {
            WriteError::Encode(e.to_string())
        }
    })?;
    out.write_all(b"\n")
        .and_then(|()| out.flush())
        .map_err(|e| WriteError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::*, delivery::Send};

    fn sample_snapshot() -> Response {
        let mut session: Session = serde_json::from_value(serde_json::json!({
            "id": "s1",
            "kind": "claude",
            "project": "/tmp",
            "cwd": "/tmp",
            "label": "s1",
            "state": "running",
            "agent_session_id": null,
            "agent_version": null,
            "untested": false,
            "pid": 1
        }))
        .unwrap();
        session.send_log = (0..10)
            .map(|k| Send {
                id: format!("send-{k}"),
                sender: "user".into(),
                at: k,
                completion_seq: 0,
                last_activity: 0,
                content: format!("hello {k} secret-tok here"),
                keys: vec![],
                submit: true,
                status: "delivered".into(),
                settle: None,
                remote: None,
                replaced: None,
            })
            .collect();
        Ok(Reply::Snapshot {
            sessions: vec![session],
            keep_awake_held: false,
            board_decisions: vec![],
            owner_decisions: vec![],
            asks: vec![],
            problem: None,
        })
    }

    #[test]
    fn streamed_reply_matches_to_vec_byte_for_byte() {
        let resp = sample_snapshot();
        let mut got = Vec::new();
        assert!(write(&mut got, &resp, None).is_ok());
        let mut want = serde_json::to_vec(&resp).unwrap();
        want.push(b'\n');
        assert_eq!(got, want);
    }

    #[test]
    fn redacted_reply_replaces_owner_token_and_appends_newline() {
        let resp = sample_snapshot();
        let mut got = Vec::new();
        assert!(write(&mut got, &resp, Some("secret-tok")).is_ok());
        assert!(got.ends_with(b"\n"));
        let text = String::from_utf8(got).unwrap();
        assert!(!text.contains("secret-tok"));
        assert!(text.contains("[redacted]"));
    }
}
