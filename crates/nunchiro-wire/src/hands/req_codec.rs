//! Flat-wire `Serialize` and `Deserialize` codecs for `HandsReq`.
use super::codec::{
    read_unique_map, reject_extra, serialize_unit_op, take_opt_string, take_opt_typed, take_typed,
};
use super::{HandsReq, vault_codec};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map as JsonMap, Value};
use std::fmt;

fn serialize_helper_req<S: Serializer>(req: &HandsReq, serializer: S) -> Result<S::Ok, S::Error> {
    match req {
        HandsReq::HelperNext {
            helper_version,
            granted_apps,
            protocol_version,
            kill_switch_ready,
            control_only,
        } => {
            let len = 2
                + usize::from(helper_version.is_some())
                + usize::from(protocol_version.is_some())
                + usize::from(kill_switch_ready.is_some())
                + usize::from(*control_only);
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_next")?;
            if let Some(v) = helper_version {
                map.serialize_entry("helper_version", v)?;
            }
            map.serialize_entry("granted_apps", granted_apps)?;
            if let Some(pv) = protocol_version {
                map.serialize_entry("protocol_version", pv)?;
            }
            if let Some(ks) = kill_switch_ready {
                map.serialize_entry("kill_switch_ready", ks)?;
            }
            if *control_only {
                map.serialize_entry("control_only", control_only)?;
            }
            map.end()
        }
        HandsReq::HelperDone {
            id,
            ok,
            result,
            error,
        } => {
            let len = 3 + usize::from(result.is_some()) + usize::from(error.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_done")?;
            map.serialize_entry("id", id)?;
            map.serialize_entry("ok", ok)?;
            if let Some(r) = result {
                map.serialize_entry("result", r)?;
            }
            if let Some(e) = error {
                map.serialize_entry("error", e)?;
            }
            map.end()
        }
        HandsReq::BridgeStage { op, args, source } => {
            let len = 3 + usize::from(source.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_bridge_stage")?;
            map.serialize_entry("bridge_op", op)?;
            map.serialize_entry("args", args)?;
            if let Some(s) = source {
                map.serialize_entry("source", s)?;
            }
            map.end()
        }
        HandsReq::BridgeExecute {
            effect_id,
            op,
            args,
        } => {
            let mut map = serializer.serialize_map(Some(4))?;
            map.serialize_entry("op", "hands_bridge_execute")?;
            map.serialize_entry("effect_id", effect_id)?;
            map.serialize_entry("bridge_op", op)?;
            map.serialize_entry("args", args)?;
            map.end()
        }
        HandsReq::BridgeReconcile { effect_id, applied } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("op", "hands_bridge_reconcile")?;
            map.serialize_entry("effect_id", effect_id)?;
            map.serialize_entry("applied", applied)?;
            map.end()
        }
        HandsReq::ShortcutAllow {
            name,
            content_sha256,
        } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("op", "hands_shortcut_allow")?;
            map.serialize_entry("name", name)?;
            map.serialize_entry("content_sha256", content_sha256)?;
            map.end()
        }
        HandsReq::ShortcutRevoke { name } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", "hands_shortcut_revoke")?;
            map.serialize_entry("name", name)?;
            map.end()
        }
        other => serialize_verb_and_app_req(other, serializer),
    }
}

fn serialize_verb_and_app_req<S: Serializer>(
    req: &HandsReq,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match req {
        HandsReq::Batch {
            bundle_id,
            snapshot_id,
            steps,
            max_steps,
            session_id,
        } => {
            let mut map = serializer.serialize_map(None)?;
            map.serialize_entry("op", "hands_batch")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.serialize_entry("snapshot_id", snapshot_id)?;
            map.serialize_entry("steps", steps)?;
            if let Some(max) = max_steps {
                map.serialize_entry("max_steps", max)?;
            }
            if let Some(sid) = session_id {
                map.serialize_entry("session_id", sid)?;
            }
            map.end()
        }
        HandsReq::StepPreview { card_id, show } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("op", "hands_step_preview")?;
            map.serialize_entry("card_id", card_id)?;
            map.serialize_entry("show", show)?;
            map.end()
        }
        HandsReq::Verb {
            target,
            snapshot_id,
            verb,
        } => {
            let len = 2 + usize::from(target.is_some()) + usize::from(snapshot_id.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_verb")?;
            if let Some(t) = target {
                map.serialize_entry("target", t)?;
            }
            if let Some(s) = snapshot_id {
                map.serialize_entry("snapshot_id", s)?;
            }
            map.serialize_entry("verb", verb)?;
            map.end()
        }
        HandsReq::AppAllow {
            bundle_id,
            team_id,
            electron,
            allow_browser,
        } => {
            let mut map = serializer.serialize_map(Some(5))?;
            map.serialize_entry("op", "hands_app_allow")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.serialize_entry("team_id", team_id)?;
            map.serialize_entry("electron", electron)?;
            map.serialize_entry("allow_browser", allow_browser)?;
            map.end()
        }
        HandsReq::AppRevoke { bundle_id } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", "hands_app_revoke")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.end()
        }
        HandsReq::KillSwitch { reason } => {
            let len = 1 + usize::from(reason.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_kill_switch")?;
            if let Some(r) = reason {
                map.serialize_entry("reason", r)?;
            }
            map.end()
        }
        HandsReq::WitnessShot { sha } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", "hands_witness_shot")?;
            map.serialize_entry("sha", sha)?;
            map.end()
        }
        HandsReq::WitnessPick {
            bundle_id,
            window_id,
        } => {
            let len = 2 + usize::from(window_id.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_witness_pick")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            if let Some(wid) = window_id {
                map.serialize_entry("window_id", wid)?;
            }
            map.end()
        }
        other => serialize_lease_req(other, serializer),
    }
}

fn serialize_lease_req<S: Serializer>(req: &HandsReq, serializer: S) -> Result<S::Ok, S::Error> {
    match req {
        HandsReq::LeaseRequest { bundle_id, note } => {
            let len = 2 + usize::from(note.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_lease_request")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            if let Some(n) = note {
                map.serialize_entry("note", n)?;
            }
            map.end()
        }
        HandsReq::LeaseRevoke {
            lease_id,
            session_id,
            bundle_id,
        } => {
            let fields = [
                ("lease_id", lease_id),
                ("session_id", session_id),
                ("bundle_id", bundle_id),
            ];
            let len = 1 + fields.iter().filter(|(_, v)| v.is_some()).count();
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_lease_revoke")?;
            for (name, value) in fields {
                if let Some(v) = value {
                    map.serialize_entry(name, v)?;
                }
            }
            map.end()
        }
        HandsReq::LeaseDone { bundle_id } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", "hands_lease_done")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.end()
        }
        HandsReq::LeaseAllow { card_id, read_text } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("op", "hands_lease_allow")?;
            map.serialize_entry("card_id", card_id)?;
            map.serialize_entry("read_text", read_text)?;
            map.end()
        }
        HandsReq::StepAllow { card_id, remember } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("op", "hands_step_allow")?;
            map.serialize_entry("card_id", card_id)?;
            map.serialize_entry("remember", remember)?;
            map.end()
        }
        HandsReq::MacAppChange { change } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", "hands_mac_app_change")?;
            map.serialize_entry("change", change)?;
            map.end()
        }
        HandsReq::MacAppIcon { bundle_id } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", "hands_mac_app_icon")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.end()
        }
        HandsReq::CardWait {
            card_id,
            wait_ms,
            left_ms,
        } => {
            let len = 3 + usize::from(wait_ms.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_card_wait")?;
            map.serialize_entry("card_id", card_id)?;
            if let Some(ms) = wait_ms {
                map.serialize_entry("wait_ms", ms)?;
            }
            map.serialize_entry("left_ms", left_ms)?;
            map.end()
        }
        other => serialize_steer_req(other, serializer),
    }
}

fn serialize_steer_req<S: Serializer>(req: &HandsReq, serializer: S) -> Result<S::Ok, S::Error> {
    match req {
        HandsReq::Takeover {
            session_id,
            bundle_id,
        }
        | HandsReq::HandBack {
            session_id,
            bundle_id,
        }
        | HandsReq::SignInPlace {
            session_id,
            bundle_id,
        } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("op", req.op_name())?;
            map.serialize_entry("session_id", session_id)?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.end()
        }
        HandsReq::HandoffRequest {
            bundle_id,
            reason,
            note,
        } => {
            let len = 3 + usize::from(note.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", req.op_name())?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.serialize_entry("reason", reason)?;
            if let Some(n) = note {
                map.serialize_entry("note", n)?;
            }
            map.end()
        }
        HandsReq::ClearSignInLock { bundle_id } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", req.op_name())?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.end()
        }
        HandsReq::OwnerStop { caller_key } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", req.op_name())?;
            map.serialize_entry("caller_key", caller_key)?;
            map.end()
        }
        other => vault_codec::serialize_vault_req(other, serializer),
    }
}

impl Serialize for HandsReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Ping => serialize_unit_op("hands_ping", serializer),
            Self::Status => serialize_unit_op("hands_status", serializer),
            Self::TccCheck => serialize_unit_op("hands_tcc_check", serializer),
            Self::ShortcutList => serialize_unit_op("hands_shortcut_list", serializer),
            Self::ShortcutAllowlist => serialize_unit_op("hands_shortcut_allowlist", serializer),
            Self::AppAllowlist => serialize_unit_op("hands_app_allowlist", serializer),
            Self::LeaseList => serialize_unit_op("hands_lease_list", serializer),
            Self::PaneState => serialize_unit_op("hands_pane_state", serializer),
            Self::Resume => serialize_unit_op("hands_resume", serializer),
            Self::MacApps => serialize_unit_op("hands_mac_apps", serializer),
            Self::RunningApps => serialize_unit_op("hands_running_apps", serializer),
            Self::GuideHidden { guide_id } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("op", "hands_guide_hidden")?;
                map.serialize_entry("guide_id", guide_id)?;
                map.end()
            }
            Self::Capabilities { target } => {
                let len = 1 + usize::from(target.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_capabilities")?;
                if let Some(t) = target {
                    map.serialize_entry("target", t)?;
                }
                map.end()
            }
            Self::CalendarList { from, to, calendar } => {
                let len = 1
                    + usize::from(from.is_some())
                    + usize::from(to.is_some())
                    + usize::from(calendar.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_calendar_list")?;
                if let Some(f) = from {
                    map.serialize_entry("from", f)?;
                }
                if let Some(t) = to {
                    map.serialize_entry("to", t)?;
                }
                if let Some(c) = calendar {
                    map.serialize_entry("calendar", c)?;
                }
                map.end()
            }
            Self::CalendarGet { event_id, calendar } => {
                let len = 2 + usize::from(calendar.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_calendar_get")?;
                map.serialize_entry("event_id", event_id)?;
                if let Some(c) = calendar {
                    map.serialize_entry("calendar", c)?;
                }
                map.end()
            }
            Self::RemindersList {
                list,
                include_completed,
            } => {
                let len = 2 + usize::from(list.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_reminders_list")?;
                if let Some(l) = list {
                    map.serialize_entry("list", l)?;
                }
                map.serialize_entry("include_completed", include_completed)?;
                map.end()
            }
            Self::NotesSearch { query, limit } => {
                let len = 2 + usize::from(limit.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_notes_search")?;
                map.serialize_entry("query", query)?;
                if let Some(l) = limit {
                    map.serialize_entry("limit", l)?;
                }
                map.end()
            }
            Self::NotesRead { note_id } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("op", "hands_notes_read")?;
                map.serialize_entry("note_id", note_id)?;
                map.end()
            }
            other => serialize_helper_req(other, serializer),
        }
    }
}

fn decode_bridge_write<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<HandsReq, E> {
    match op {
        "hands_bridge_stage" => {
            let op = take_typed(fields, "bridge_op")?;
            let args = take_typed(fields, "args")?;
            let source = take_opt_string(fields, "source")?;
            reject_extra(fields, &["op", "bridge_op", "args", "source"])?;
            Ok(HandsReq::BridgeStage { op, args, source })
        }
        "hands_bridge_execute" => {
            let effect_id = take_typed(fields, "effect_id")?;
            let op = take_typed(fields, "bridge_op")?;
            let args = take_typed(fields, "args")?;
            reject_extra(fields, &["op", "effect_id", "bridge_op", "args"])?;
            Ok(HandsReq::BridgeExecute {
                effect_id,
                op,
                args,
            })
        }
        "hands_bridge_reconcile" => {
            let effect_id = take_typed(fields, "effect_id")?;
            let applied = take_typed(fields, "applied")?;
            reject_extra(fields, &["op", "effect_id", "applied"])?;
            Ok(HandsReq::BridgeReconcile { effect_id, applied })
        }
        "hands_shortcut_allow" => {
            let name = take_typed(fields, "name")?;
            let content_sha256 = take_typed(fields, "content_sha256")?;
            reject_extra(fields, &["op", "name", "content_sha256"])?;
            Ok(HandsReq::ShortcutAllow {
                name,
                content_sha256,
            })
        }
        "hands_shortcut_revoke" => {
            let name = take_typed(fields, "name")?;
            reject_extra(fields, &["op", "name"])?;
            Ok(HandsReq::ShortcutRevoke { name })
        }
        "hands_batch" => decode_batch(fields),
        "hands_step_preview" => {
            let card_id: String = take_typed(fields, "card_id")?;
            if card_id.trim().is_empty() {
                return Err(de::Error::custom("empty card_id"));
            }
            let show = take_typed(fields, "show")?;
            reject_extra(fields, &["op", "card_id", "show"])?;
            Ok(HandsReq::StepPreview { card_id, show })
        }
        "hands_verb" => {
            let target = take_opt_string(fields, "target")?;
            let snapshot_id = take_opt_string(fields, "snapshot_id")?;
            let verb = take_typed(fields, "verb")?;
            reject_extra(fields, &["op", "target", "snapshot_id", "verb"])?;
            Ok(HandsReq::Verb {
                target,
                snapshot_id,
                verb,
            })
        }
        "hands_app_allow" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            let team_id = take_typed(fields, "team_id")?;
            let electron = take_opt_typed(fields, "electron")?.unwrap_or(false);
            let allow_browser = take_opt_typed(fields, "allow_browser")?.unwrap_or(false);
            reject_extra(
                fields,
                &["op", "bundle_id", "team_id", "electron", "allow_browser"],
            )?;
            Ok(HandsReq::AppAllow {
                bundle_id,
                team_id,
                electron,
                allow_browser,
            })
        }
        "hands_app_revoke" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            reject_extra(fields, &["op", "bundle_id"])?;
            Ok(HandsReq::AppRevoke { bundle_id })
        }
        other => decode_lease_req(other, fields),
    }
}

fn decode_lease_req<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<HandsReq, E> {
    match op {
        "hands_lease_request" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            let note = take_opt_string(fields, "note")?;
            reject_extra(fields, &["op", "bundle_id", "note"])?;
            Ok(HandsReq::LeaseRequest { bundle_id, note })
        }
        "hands_lease_revoke" => {
            let lease_id = super::codec::revoke_selector(fields, "lease_id")?;
            let session_id = super::codec::revoke_selector(fields, "session_id")?;
            let bundle_id = super::codec::revoke_selector(fields, "bundle_id")?;
            reject_extra(fields, &["op", "lease_id", "session_id", "bundle_id"])?;
            Ok(HandsReq::LeaseRevoke {
                lease_id,
                session_id,
                bundle_id,
            })
        }
        "hands_lease_done" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            reject_extra(fields, &["op", "bundle_id"])?;
            Ok(HandsReq::LeaseDone { bundle_id })
        }
        "hands_lease_allow" => {
            let card_id = take_typed(fields, "card_id")?;
            let read_text = take_typed(fields, "read_text")?;
            reject_extra(fields, &["op", "card_id", "read_text"])?;
            Ok(HandsReq::LeaseAllow { card_id, read_text })
        }
        "hands_step_allow" => {
            let card_id = take_typed(fields, "card_id")?;
            let remember = take_typed(fields, "remember")?;
            reject_extra(fields, &["op", "card_id", "remember"])?;
            Ok(HandsReq::StepAllow { card_id, remember })
        }
        "hands_mac_app_change" => {
            let change = take_typed(fields, "change")?;
            reject_extra(fields, &["op", "change"])?;
            Ok(HandsReq::MacAppChange { change })
        }
        "hands_mac_app_icon" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            reject_extra(fields, &["op", "bundle_id"])?;
            Ok(HandsReq::MacAppIcon { bundle_id })
        }
        "hands_card_wait" => {
            let card_id = take_typed(fields, "card_id")?;
            let wait_ms = take_opt_typed(fields, "wait_ms")?;
            let left_ms = take_typed(fields, "left_ms")?;
            reject_extra(fields, &["op", "card_id", "wait_ms", "left_ms"])?;
            Ok(HandsReq::CardWait {
                card_id,
                wait_ms,
                left_ms,
            })
        }
        other => decode_pane_req(other, fields),
    }
}

fn decode_pane_req<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<HandsReq, E> {
    match op {
        "hands_kill_switch" => {
            let reason = take_opt_string(fields, "reason")?;
            reject_extra(fields, &["op", "reason"])?;
            Ok(HandsReq::KillSwitch { reason })
        }
        "hands_takeover" | "hands_hand_back" | "hands_sign_in_place" => {
            let session_id = take_typed(fields, "session_id")?;
            let bundle_id = take_typed(fields, "bundle_id")?;
            reject_extra(fields, &["op", "session_id", "bundle_id"])?;
            Ok(match op {
                "hands_takeover" => HandsReq::Takeover {
                    session_id,
                    bundle_id,
                },
                "hands_hand_back" => HandsReq::HandBack {
                    session_id,
                    bundle_id,
                },
                _ => HandsReq::SignInPlace {
                    session_id,
                    bundle_id,
                },
            })
        }
        "hands_handoff_request" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            let reason = take_typed(fields, "reason")?;
            let note = take_opt_string(fields, "note")?;
            reject_extra(fields, &["op", "bundle_id", "reason", "note"])?;
            Ok(HandsReq::HandoffRequest {
                bundle_id,
                reason,
                note,
            })
        }
        "hands_clear_sign_in_lock" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            reject_extra(fields, &["op", "bundle_id"])?;
            Ok(HandsReq::ClearSignInLock { bundle_id })
        }
        "hands_owner_stop" => {
            let caller_key = take_typed(fields, "caller_key")?;
            reject_extra(fields, &["op", "caller_key"])?;
            Ok(HandsReq::OwnerStop { caller_key })
        }
        "hands_witness_shot" => {
            let sha = take_typed(fields, "sha")?;
            reject_extra(fields, &["op", "sha"])?;
            Ok(HandsReq::WitnessShot { sha })
        }
        "hands_witness_pick" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            let window_id = take_opt_typed(fields, "window_id")?;
            reject_extra(fields, &["op", "bundle_id", "window_id"])?;
            Ok(HandsReq::WitnessPick {
                bundle_id,
                window_id,
            })
        }
        other => vault_codec::decode_vault_req(other, fields),
    }
}

fn decode_bridge_req<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<HandsReq, E> {
    match op {
        "hands_next" => {
            let helper_version = take_opt_string(fields, "helper_version")?;
            let granted_apps = take_opt_typed(fields, "granted_apps")?.unwrap_or_default();
            let protocol_version = take_opt_typed(fields, "protocol_version")?;
            let kill_switch_ready = take_opt_typed(fields, "kill_switch_ready")?;
            let control_only = take_opt_typed(fields, "control_only")?.unwrap_or(false);
            reject_extra(
                fields,
                &[
                    "op",
                    "helper_version",
                    "granted_apps",
                    "protocol_version",
                    "kill_switch_ready",
                    "control_only",
                ],
            )?;
            Ok(HandsReq::HelperNext {
                helper_version,
                granted_apps,
                protocol_version,
                kill_switch_ready,
                control_only,
            })
        }
        "hands_guide_hidden" => {
            let guide_id = take_typed(fields, "guide_id")?;
            reject_extra(fields, &["op", "guide_id"])?;
            Ok(HandsReq::GuideHidden { guide_id })
        }
        "hands_done" => {
            let id = take_typed(fields, "id")?;
            let ok = take_typed(fields, "ok")?;
            let result = match fields.remove("result") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v),
            };
            let error = take_opt_string(fields, "error")?;
            reject_extra(fields, &["op", "id", "ok", "result", "error"])?;
            Ok(HandsReq::HelperDone {
                id,
                ok,
                result,
                error,
            })
        }
        "hands_calendar_list" => {
            let from = take_opt_string(fields, "from")?;
            let to = take_opt_string(fields, "to")?;
            let calendar = take_opt_string(fields, "calendar")?;
            reject_extra(fields, &["op", "from", "to", "calendar"])?;
            Ok(HandsReq::CalendarList { from, to, calendar })
        }
        "hands_calendar_get" => {
            let event_id = take_typed(fields, "event_id")?;
            let calendar = take_opt_string(fields, "calendar")?;
            reject_extra(fields, &["op", "event_id", "calendar"])?;
            Ok(HandsReq::CalendarGet { event_id, calendar })
        }
        "hands_reminders_list" => {
            let list = take_opt_string(fields, "list")?;
            let include_completed = take_opt_typed(fields, "include_completed")?.unwrap_or(false);
            reject_extra(fields, &["op", "list", "include_completed"])?;
            Ok(HandsReq::RemindersList {
                list,
                include_completed,
            })
        }
        "hands_notes_search" => {
            let query = take_typed(fields, "query")?;
            let limit = take_opt_typed(fields, "limit")?;
            reject_extra(fields, &["op", "query", "limit"])?;
            Ok(HandsReq::NotesSearch { query, limit })
        }
        "hands_notes_read" => {
            let note_id = take_typed(fields, "note_id")?;
            reject_extra(fields, &["op", "note_id"])?;
            Ok(HandsReq::NotesRead { note_id })
        }
        other => decode_bridge_write(other, fields),
    }
}

impl<'de> Deserialize<'de> for HandsReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HandsReqVisitor;

        impl<'de> Visitor<'de> for HandsReqVisitor {
            type Value = HandsReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a hands request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                match op.as_str() {
                    "hands_ping" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::Ping)
                    }
                    "hands_status" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::Status)
                    }
                    "hands_tcc_check" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::TccCheck)
                    }
                    "hands_shortcut_list" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::ShortcutList)
                    }
                    "hands_shortcut_allowlist" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::ShortcutAllowlist)
                    }
                    "hands_app_allowlist" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::AppAllowlist)
                    }
                    "hands_lease_list" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::LeaseList)
                    }
                    "hands_pane_state" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::PaneState)
                    }
                    "hands_resume" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::Resume)
                    }
                    "hands_mac_apps" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::MacApps)
                    }
                    "hands_running_apps" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::RunningApps)
                    }
                    "hands_capabilities" => {
                        let target = take_opt_string(&mut fields, "target")?;
                        reject_extra(&fields, &["op", "target"])?;
                        Ok(HandsReq::Capabilities { target })
                    }
                    other => decode_bridge_req(other, &mut fields),
                }
            }
        }

        deserializer.deserialize_map(HandsReqVisitor)
    }
}

fn decode_batch<E: de::Error>(fields: &mut JsonMap<String, Value>) -> Result<HandsReq, E> {
    let bundle_id = take_typed(fields, "bundle_id")?;
    let snapshot_id = take_typed(fields, "snapshot_id")?;
    let steps = take_typed(fields, "steps")?;
    let max_steps = take_opt_typed(fields, "max_steps")?;
    let session_id = take_opt_string(fields, "session_id")?;
    reject_extra(
        fields,
        &[
            "op",
            "bundle_id",
            "snapshot_id",
            "steps",
            "max_steps",
            "session_id",
        ],
    )?;
    let req = HandsReq::Batch {
        bundle_id,
        snapshot_id,
        steps,
        max_steps,
        session_id,
    };
    req.validate_batch().map_err(de::Error::custom)?;
    Ok(req)
}
