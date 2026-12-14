use super::{
    HANDS_ALL_OPS, HandsReply, HandsReq, reject_extra, take_opt_string, take_opt_typed, take_typed,
};
use serde::Serializer;
use serde::de;
use serde::ser::SerializeMap;
use serde_json::{Map as JsonMap, Value};

pub(super) fn serialize_live_req<S: Serializer>(
    req: &HandsReq,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match req {
        HandsReq::LiveStreamStart {
            bundle_id,
            window_id,
        } => {
            let len = 2 + usize::from(window_id.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_live_stream_start")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            if let Some(wid) = window_id {
                map.serialize_entry("window_id", wid)?;
            }
            map.end()
        }
        HandsReq::LiveStreamStop { bundle_id } => {
            let len = 1 + usize::from(bundle_id.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_live_stream_stop")?;
            if let Some(bid) = bundle_id {
                map.serialize_entry("bundle_id", bid)?;
            }
            map.end()
        }
        HandsReq::LiveFrame { bundle_id } => {
            let len = 1 + usize::from(bundle_id.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_live_frame")?;
            if let Some(bid) = bundle_id {
                map.serialize_entry("bundle_id", bid)?;
            }
            map.end()
        }
        HandsReq::LiveFramePush {
            bundle_id,
            window_title,
            content_type,
            frame_b64,
            sha256,
            width,
            height,
            seq,
            stopped,
        } => {
            let len = 9 + usize::from(*stopped);
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_live_frame_push")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.serialize_entry("window_title", window_title)?;
            map.serialize_entry("content_type", content_type)?;
            map.serialize_entry("frame_b64", frame_b64)?;
            map.serialize_entry("sha256", sha256)?;
            map.serialize_entry("width", width)?;
            map.serialize_entry("height", height)?;
            map.serialize_entry("seq", seq)?;
            if *stopped {
                map.serialize_entry("stopped", stopped)?;
            }
            map.end()
        }
        _ => unreachable!(),
    }
}

fn decode_live_frame_push<E: de::Error>(
    fields: &mut JsonMap<String, Value>,
) -> Result<HandsReq, E> {
    let stopped = take_opt_typed(fields, "stopped")?.unwrap_or(false);
    let bundle_id = take_typed(fields, "bundle_id")?;
    let (window_title, content_type, frame_b64, sha256, width, height, seq) = if stopped {
        (
            take_opt_string(fields, "window_title")?.unwrap_or_default(),
            take_opt_string(fields, "content_type")?.unwrap_or_default(),
            take_opt_string(fields, "frame_b64")?.unwrap_or_default(),
            take_opt_string(fields, "sha256")?.unwrap_or_default(),
            take_opt_typed(fields, "width")?.unwrap_or(0),
            take_opt_typed(fields, "height")?.unwrap_or(0),
            take_opt_typed(fields, "seq")?.unwrap_or(0),
        )
    } else {
        (
            take_typed(fields, "window_title")?,
            take_typed(fields, "content_type")?,
            take_typed(fields, "frame_b64")?,
            take_typed(fields, "sha256")?,
            take_typed(fields, "width")?,
            take_typed(fields, "height")?,
            take_typed(fields, "seq")?,
        )
    };
    reject_extra(
        fields,
        &[
            "op",
            "bundle_id",
            "window_title",
            "content_type",
            "frame_b64",
            "sha256",
            "width",
            "height",
            "seq",
            "stopped",
        ],
    )?;
    Ok(HandsReq::LiveFramePush {
        bundle_id,
        window_title,
        content_type,
        frame_b64,
        sha256,
        width,
        height,
        seq,
        stopped,
    })
}

pub(super) fn decode_live_req<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<HandsReq, E> {
    match op {
        "hands_live_stream_start" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            let window_id = take_opt_typed(fields, "window_id")?;
            reject_extra(fields, &["op", "bundle_id", "window_id"])?;
            Ok(HandsReq::LiveStreamStart {
                bundle_id,
                window_id,
            })
        }
        "hands_live_stream_stop" => {
            let bundle_id = take_opt_string(fields, "bundle_id")?;
            reject_extra(fields, &["op", "bundle_id"])?;
            Ok(HandsReq::LiveStreamStop { bundle_id })
        }
        "hands_live_frame" => {
            let bundle_id = take_opt_string(fields, "bundle_id")?;
            reject_extra(fields, &["op", "bundle_id"])?;
            Ok(HandsReq::LiveFrame { bundle_id })
        }
        "hands_live_frame_push" => decode_live_frame_push(fields),
        other => Err(de::Error::unknown_variant(other, HANDS_ALL_OPS)),
    }
}

pub(super) fn serialize_live_reply<S: Serializer>(
    reply: &HandsReply,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match reply {
        HandsReply::LiveStreamStatus {
            active,
            bundle_id,
            window_title,
            fps,
        } => {
            let len = 3 + usize::from(bundle_id.is_some()) + usize::from(window_title.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("type", "hands_live_stream_status")?;
            map.serialize_entry("active", active)?;
            if let Some(bid) = bundle_id {
                map.serialize_entry("bundle_id", bid)?;
            }
            if let Some(title) = window_title {
                map.serialize_entry("window_title", title)?;
            }
            map.serialize_entry("fps", fps)?;
            map.end()
        }
        HandsReply::LiveFrame {
            active,
            bundle_id,
            window_title,
            content_type,
            frame_b64,
            sha256,
            width,
            height,
            seq,
            ts_ms,
            fps,
            cursor,
        } => {
            let len = 7
                + usize::from(bundle_id.is_some())
                + usize::from(window_title.is_some())
                + usize::from(content_type.is_some())
                + usize::from(frame_b64.is_some())
                + usize::from(sha256.is_some())
                + usize::from(cursor.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("type", "hands_live_frame")?;
            map.serialize_entry("active", active)?;
            if let Some(bid) = bundle_id {
                map.serialize_entry("bundle_id", bid)?;
            }
            if let Some(title) = window_title {
                map.serialize_entry("window_title", title)?;
            }
            if let Some(ct) = content_type {
                map.serialize_entry("content_type", ct)?;
            }
            if let Some(b64) = frame_b64 {
                map.serialize_entry("frame_b64", b64)?;
            }
            if let Some(sha) = sha256 {
                map.serialize_entry("sha256", sha)?;
            }
            map.serialize_entry("width", width)?;
            map.serialize_entry("height", height)?;
            map.serialize_entry("seq", seq)?;
            map.serialize_entry("ts_ms", ts_ms)?;
            map.serialize_entry("fps", fps)?;
            if let Some(c) = cursor {
                map.serialize_entry("cursor", c)?;
            }
            map.end()
        }
        _ => unreachable!(),
    }
}

pub(super) fn decode_live_reply<E: de::Error>(
    kind: &str,
    fields: &mut JsonMap<String, Value>,
) -> Option<Result<HandsReply, E>> {
    match kind {
        "hands_live_stream_status" => Some((|| {
            Ok(HandsReply::LiveStreamStatus {
                active: take_typed(fields, "active")?,
                bundle_id: take_opt_string(fields, "bundle_id")?,
                window_title: take_opt_string(fields, "window_title")?,
                fps: take_typed(fields, "fps")?,
            })
        })()),
        "hands_live_frame" => Some((|| {
            Ok(HandsReply::LiveFrame {
                active: take_typed(fields, "active")?,
                bundle_id: take_opt_string(fields, "bundle_id")?,
                window_title: take_opt_string(fields, "window_title")?,
                content_type: take_opt_string(fields, "content_type")?,
                frame_b64: take_opt_string(fields, "frame_b64")?,
                sha256: take_opt_string(fields, "sha256")?,
                width: take_typed(fields, "width")?,
                height: take_typed(fields, "height")?,
                seq: take_typed(fields, "seq")?,
                ts_ms: take_typed(fields, "ts_ms")?,
                fps: take_typed(fields, "fps")?,
                cursor: match fields.remove("cursor") {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(v),
                },
            })
        })()),
        _ => None,
    }
}
