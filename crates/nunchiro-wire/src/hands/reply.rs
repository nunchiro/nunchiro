//! Hands domain reply enum and forward-compatible flat-wire codecs (ADR 0004).
use super::codec::{read_unique_map, take_opt_string, take_opt_typed, take_typed};
use super::vault_codec;
use crate::envelope::UnknownVariant;
use nunchiro_vocab::{VaultItem, VerifiedPlace};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map as JsonMap, Value};
use std::fmt;

/// Exact list of known `type` discriminator values for `HandsReply`.
const HANDS_REPLY_TYPES: &[&str] = &[
    "hands_pong",
    "hands_status",
    "hands_capabilities",
    "hands_tcc_check",
    "hands_job",
    "hands_ack",
    "hands_bridge_result",
    "hands_bridge_staged",
    "hands_shortcut_allowlist",
    "hands_batch",
    "hands_verb_result",
    "hands_app_allowlist",
    "hands_mac_apps",
    "hands_lease_requested",
    "hands_lease_list",
    "hands_pane_state",
    "hands_sign_in_place",
    "hands_vault_list",
    "hands_secret_sheet",
    "hands_kill_switch",
    "hands_witness_shot",
    "hands_witness_pick",
    "hands_live_stream_status",
    "hands_live_frame",
];

/// Reply enum for the hands domain with forward-compatible `Unknown` fallback (ADR 0004).
#[derive(Debug, Clone, PartialEq)]
pub enum HandsReply {
    Pong {
        protocol_version: u32,
    },
    Status {
        available: bool,
        helper_version: Option<String>,
        granted_apps: Vec<String>,
    },
    Capabilities {
        protocol_version: u32,
        ops: Vec<String>,
        target: Option<String>,
        supported: bool,
    },
    TccCheck {
        warning: bool,
        held: Vec<String>,
        grants: Value,
    },
    HelperJob {
        job: Option<Value>,
    },
    Ack,
    BridgeResult {
        op: String,
        data: Value,
    },
    BridgeStaged {
        card_id: String,
        effect_id: String,
        op: String,
        args_hash: String,
    },
    ShortcutAllowlist {
        entries: Vec<Value>,
    },
    Batch {
        steps: Vec<super::BatchStatus>,
        stop_reason: Option<String>,
        snapshot: Option<Value>,
    },
    VerbResult {
        verb: String,
        data: Value,
    },
    AppAllowlist {
        entries: Vec<Value>,
    },
    /// The Mac apps page, one app's icon, or the running apps: what the request asked for.
    MacApps {
        data: Value,
    },
    LeaseRequested {
        card_id: String,
        bundle_id: String,
        waiting: String,
    },
    LeaseList {
        leases: Vec<Value>,
    },
    PaneState {
        available: bool,
        kill_switch_ready: bool,
        /// The owner stopped Hands and has not resumed it (the durable Stop latch).
        stopped: bool,
        hotkey: String,
        leases: Vec<Value>,
        ax_outline: Option<Value>,
        latest_witness: Option<Value>,
        log: Vec<Value>,
        /// Apps the owner works in now.
        takeovers: Vec<Value>,
        /// Apps agents may not read after the owner signed in there.
        sign_in_locks: Vec<Value>,
    },
    /// Where the owner is about to type, as Nunchiro read it.
    SignInPlace {
        place: VerifiedPlace,
        /// The address is another one than when the owner began.
        moved: bool,
        in_control: bool,
    },
    /// Saved sign-ins by name. A password or the key of a code never leaves the helper.
    VaultList {
        items: Vec<VaultItem>,
    },
    /// The helper's window for a password: `open`, `saved`, `once`, `closed`, or why it did not save.
    SecretSheet {
        sheet: String,
        state: String,
        item: Option<VaultItem>,
    },
    KillSwitch {
        leases_ended: u32,
        jobs_aborted: u32,
        cards_retired: u32,
    },
    WitnessShot {
        png_b64: String,
        content_type: String,
    },
    WitnessPick {
        bundle_id: String,
        window_title: String,
        png_sha256: String,
        png_b64: String,
        content_type: String,
        width: u32,
        height: u32,
    },
    LiveStreamStatus {
        active: bool,
        bundle_id: Option<String>,
        window_title: Option<String>,
        fps: f64,
    },
    LiveFrame {
        active: bool,
        bundle_id: Option<String>,
        window_title: Option<String>,
        content_type: Option<String>,
        frame_b64: Option<String>,
        sha256: Option<String>,
        width: u32,
        height: u32,
        seq: u64,
        ts_ms: u64,
        fps: f64,
        cursor: Option<Value>,
    },
    Unknown(UnknownVariant),
}

fn serialize_unknown_reply<S: Serializer>(
    u: &UnknownVariant,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if HANDS_REPLY_TYPES.contains(&u.kind.as_str()) {
        return Err(serde::ser::Error::custom(format!(
            "HandsReply::Unknown cannot serialize known reply type `{}`",
            u.kind
        )));
    }
    if let Value::Object(obj) = &u.raw {
        let len = obj.len() + usize::from(!obj.contains_key("type"));
        let mut map = serializer.serialize_map(Some(len))?;
        map.serialize_entry("type", &u.kind)?;
        for (k, v) in obj {
            if k != "type" {
                map.serialize_entry(k, v)?;
            }
        }
        map.end()
    } else {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("type", &u.kind)?;
        map.serialize_entry("raw", &u.raw)?;
        map.end()
    }
}

fn serialize_bridge_reply<S: Serializer>(
    reply: &HandsReply,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match reply {
        HandsReply::TccCheck {
            warning,
            held,
            grants,
        } => {
            let mut map = serializer.serialize_map(Some(4))?;
            map.serialize_entry("type", "hands_tcc_check")?;
            map.serialize_entry("warning", warning)?;
            map.serialize_entry("held", held)?;
            map.serialize_entry("grants", grants)?;
            map.end()
        }
        HandsReply::HelperJob { job } => {
            let len = 1 + usize::from(job.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("type", "hands_job")?;
            if let Some(j) = job {
                map.serialize_entry("job", j)?;
            }
            map.end()
        }
        HandsReply::Ack => {
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_entry("type", "hands_ack")?;
            map.end()
        }
        HandsReply::BridgeResult { op, data } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("type", "hands_bridge_result")?;
            map.serialize_entry("op", op)?;
            map.serialize_entry("data", data)?;
            map.end()
        }
        HandsReply::BridgeStaged {
            card_id,
            effect_id,
            op,
            args_hash,
        } => {
            let mut map = serializer.serialize_map(Some(5))?;
            map.serialize_entry("type", "hands_bridge_staged")?;
            map.serialize_entry("card_id", card_id)?;
            map.serialize_entry("effect_id", effect_id)?;
            map.serialize_entry("op", op)?;
            map.serialize_entry("args_hash", args_hash)?;
            map.end()
        }
        HandsReply::ShortcutAllowlist { entries } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("type", "hands_shortcut_allowlist")?;
            map.serialize_entry("entries", entries)?;
            map.end()
        }
        HandsReply::VerbResult { verb, data } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("type", "hands_verb_result")?;
            map.serialize_entry("verb", verb)?;
            map.serialize_entry("data", data)?;
            map.end()
        }
        HandsReply::AppAllowlist { entries } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("type", "hands_app_allowlist")?;
            map.serialize_entry("entries", entries)?;
            map.end()
        }
        HandsReply::MacApps { data } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("type", "hands_mac_apps")?;
            map.serialize_entry("data", data)?;
            map.end()
        }
        HandsReply::LeaseRequested {
            card_id,
            bundle_id,
            waiting,
        } => {
            let mut map = serializer.serialize_map(Some(4))?;
            map.serialize_entry("type", "hands_lease_requested")?;
            map.serialize_entry("card_id", card_id)?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.serialize_entry("waiting", waiting)?;
            map.end()
        }
        HandsReply::LeaseList { leases } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("type", "hands_lease_list")?;
            map.serialize_entry("leases", leases)?;
            map.end()
        }
        other => serialize_pane_reply(other, serializer),
    }
}

fn serialize_pane_reply<S: Serializer>(
    reply: &HandsReply,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match reply {
        HandsReply::PaneState {
            available,
            kill_switch_ready,
            stopped,
            hotkey,
            leases,
            ax_outline,
            latest_witness,
            log,
            takeovers,
            sign_in_locks,
        } => {
            let len = 7
                + usize::from(ax_outline.is_some())
                + usize::from(latest_witness.is_some())
                + usize::from(!takeovers.is_empty())
                + usize::from(!sign_in_locks.is_empty());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("type", "hands_pane_state")?;
            map.serialize_entry("available", available)?;
            map.serialize_entry("kill_switch_ready", kill_switch_ready)?;
            map.serialize_entry("stopped", stopped)?;
            map.serialize_entry("hotkey", hotkey)?;
            map.serialize_entry("leases", leases)?;
            if let Some(ax) = ax_outline {
                map.serialize_entry("ax_outline", ax)?;
            }
            if let Some(w) = latest_witness {
                map.serialize_entry("latest_witness", w)?;
            }
            map.serialize_entry("log", log)?;
            if !takeovers.is_empty() {
                map.serialize_entry("takeovers", takeovers)?;
            }
            if !sign_in_locks.is_empty() {
                map.serialize_entry("sign_in_locks", sign_in_locks)?;
            }
            map.end()
        }
        HandsReply::SignInPlace {
            place,
            moved,
            in_control,
        } => {
            let mut map = serializer.serialize_map(Some(4))?;
            map.serialize_entry("type", "hands_sign_in_place")?;
            map.serialize_entry("place", place)?;
            map.serialize_entry("moved", moved)?;
            map.serialize_entry("in_control", in_control)?;
            map.end()
        }
        HandsReply::KillSwitch {
            leases_ended,
            jobs_aborted,
            cards_retired,
        } => {
            let mut map = serializer.serialize_map(Some(4))?;
            map.serialize_entry("type", "hands_kill_switch")?;
            map.serialize_entry("leases_ended", leases_ended)?;
            map.serialize_entry("jobs_aborted", jobs_aborted)?;
            map.serialize_entry("cards_retired", cards_retired)?;
            map.end()
        }
        HandsReply::WitnessShot {
            png_b64,
            content_type,
        } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("type", "hands_witness_shot")?;
            map.serialize_entry("png_b64", png_b64)?;
            map.serialize_entry("content_type", content_type)?;
            map.end()
        }
        HandsReply::WitnessPick {
            bundle_id,
            window_title,
            png_sha256,
            png_b64,
            content_type,
            width,
            height,
        } => {
            let mut map = serializer.serialize_map(Some(8))?;
            map.serialize_entry("type", "hands_witness_pick")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.serialize_entry("window_title", window_title)?;
            map.serialize_entry("png_sha256", png_sha256)?;
            map.serialize_entry("png_b64", png_b64)?;
            map.serialize_entry("content_type", content_type)?;
            map.serialize_entry("width", width)?;
            map.serialize_entry("height", height)?;
            map.end()
        }
        HandsReply::Unknown(u) => serialize_unknown_reply(u, serializer),
        other => vault_codec::serialize_vault_reply(other, serializer),
    }
}

impl Serialize for HandsReply {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Pong { protocol_version } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("type", "hands_pong")?;
                map.serialize_entry("protocol_version", protocol_version)?;
                map.end()
            }
            Self::Status {
                available,
                helper_version,
                granted_apps,
            } => {
                let len = 3 + usize::from(helper_version.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("type", "hands_status")?;
                map.serialize_entry("available", available)?;
                if let Some(v) = helper_version {
                    map.serialize_entry("helper_version", v)?;
                }
                map.serialize_entry("granted_apps", granted_apps)?;
                map.end()
            }
            HandsReply::Batch {
                steps,
                stop_reason,
                snapshot,
            } => {
                let mut map = serializer.serialize_map(Some(4))?;
                map.serialize_entry("type", "hands_batch")?;
                map.serialize_entry("steps", steps)?;
                map.serialize_entry("stop_reason", stop_reason)?;
                map.serialize_entry("snapshot", snapshot)?;
                map.end()
            }
            Self::Capabilities {
                protocol_version,
                ops,
                target,
                supported,
            } => {
                let len = 4 + usize::from(target.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("type", "hands_capabilities")?;
                map.serialize_entry("protocol_version", protocol_version)?;
                map.serialize_entry("ops", ops)?;
                if let Some(t) = target {
                    map.serialize_entry("target", t)?;
                }
                map.serialize_entry("supported", supported)?;
                map.end()
            }
            other => serialize_bridge_reply(other, serializer),
        }
    }
}

fn decode_pane_or_unknown_reply<E: de::Error>(
    kind: String,
    mut fields: JsonMap<String, Value>,
) -> Result<HandsReply, E> {
    match kind.as_str() {
        "hands_pane_state" => Ok(HandsReply::PaneState {
            available: take_typed(&mut fields, "available")?,
            kill_switch_ready: take_typed(&mut fields, "kill_switch_ready")?,
            stopped: take_opt_typed(&mut fields, "stopped")?.unwrap_or(false),
            hotkey: take_typed(&mut fields, "hotkey")?,
            leases: take_typed(&mut fields, "leases")?,
            ax_outline: match fields.remove("ax_outline") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v),
            },
            latest_witness: match fields.remove("latest_witness") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v),
            },
            log: take_typed(&mut fields, "log")?,
            takeovers: take_opt_typed(&mut fields, "takeovers")?.unwrap_or_default(),
            sign_in_locks: take_opt_typed(&mut fields, "sign_in_locks")?.unwrap_or_default(),
        }),
        "hands_sign_in_place" => Ok(HandsReply::SignInPlace {
            place: take_typed(&mut fields, "place")?,
            moved: take_typed(&mut fields, "moved")?,
            in_control: take_typed(&mut fields, "in_control")?,
        }),
        "hands_kill_switch" => Ok(HandsReply::KillSwitch {
            leases_ended: take_typed(&mut fields, "leases_ended")?,
            jobs_aborted: take_typed(&mut fields, "jobs_aborted")?,
            cards_retired: take_typed(&mut fields, "cards_retired")?,
        }),
        "hands_witness_shot" => Ok(HandsReply::WitnessShot {
            png_b64: take_typed(&mut fields, "png_b64")?,
            content_type: take_typed(&mut fields, "content_type")?,
        }),
        "hands_witness_pick" => Ok(HandsReply::WitnessPick {
            bundle_id: take_typed(&mut fields, "bundle_id")?,
            window_title: take_typed(&mut fields, "window_title")?,
            png_sha256: take_typed(&mut fields, "png_sha256")?,
            png_b64: take_typed(&mut fields, "png_b64")?,
            content_type: take_typed(&mut fields, "content_type")?,
            width: take_typed(&mut fields, "width")?,
            height: take_typed(&mut fields, "height")?,
        }),
        _ => {
            if let Some(res) = vault_codec::decode_vault_reply(&kind, &mut fields) {
                return res;
            }
            let mut raw_obj = JsonMap::with_capacity(fields.len() + 1);
            raw_obj.insert("type".into(), Value::String(kind.clone()));
            raw_obj.extend(fields);
            Ok(HandsReply::Unknown(UnknownVariant {
                kind,
                raw: Value::Object(raw_obj),
            }))
        }
    }
}

impl<'de> Deserialize<'de> for HandsReply {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HandsReplyVisitor;

        impl<'de> Visitor<'de> for HandsReplyVisitor {
            type Value = HandsReply;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a hands reply JSON object with a `type` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (kind, mut fields) = read_unique_map(map, "type")?;
                match kind.as_str() {
                    "hands_pong" => Ok(HandsReply::Pong {
                        protocol_version: take_typed(&mut fields, "protocol_version")?,
                    }),
                    "hands_status" => Ok(HandsReply::Status {
                        available: take_typed(&mut fields, "available")?,
                        helper_version: take_opt_string(&mut fields, "helper_version")?,
                        granted_apps: take_typed(&mut fields, "granted_apps")?,
                    }),
                    "hands_capabilities" => Ok(HandsReply::Capabilities {
                        protocol_version: take_typed(&mut fields, "protocol_version")?,
                        ops: take_typed(&mut fields, "ops")?,
                        target: take_opt_string(&mut fields, "target")?,
                        supported: take_typed(&mut fields, "supported")?,
                    }),
                    "hands_tcc_check" => Ok(HandsReply::TccCheck {
                        warning: take_typed(&mut fields, "warning")?,
                        held: take_typed(&mut fields, "held")?,
                        grants: take_typed(&mut fields, "grants")?,
                    }),
                    "hands_job" => Ok(HandsReply::HelperJob {
                        job: match fields.remove("job") {
                            None | Some(Value::Null) => None,
                            Some(v) => Some(v),
                        },
                    }),
                    "hands_ack" => Ok(HandsReply::Ack),
                    "hands_bridge_result" => Ok(HandsReply::BridgeResult {
                        op: take_typed(&mut fields, "op")?,
                        data: take_typed(&mut fields, "data")?,
                    }),
                    "hands_bridge_staged" => Ok(HandsReply::BridgeStaged {
                        card_id: take_typed(&mut fields, "card_id")?,
                        effect_id: take_typed(&mut fields, "effect_id")?,
                        op: take_typed(&mut fields, "op")?,
                        args_hash: take_typed(&mut fields, "args_hash")?,
                    }),
                    "hands_shortcut_allowlist" => Ok(HandsReply::ShortcutAllowlist {
                        entries: take_typed(&mut fields, "entries")?,
                    }),
                    "hands_batch" => Ok(HandsReply::Batch {
                        steps: take_typed(&mut fields, "steps")?,
                        stop_reason: take_opt_string(&mut fields, "stop_reason")?,
                        snapshot: take_opt_typed(&mut fields, "snapshot")?,
                    }),
                    "hands_verb_result" => Ok(HandsReply::VerbResult {
                        verb: take_typed(&mut fields, "verb")?,
                        data: take_typed(&mut fields, "data")?,
                    }),
                    "hands_app_allowlist" => Ok(HandsReply::AppAllowlist {
                        entries: take_typed(&mut fields, "entries")?,
                    }),
                    "hands_mac_apps" => Ok(HandsReply::MacApps {
                        data: take_typed(&mut fields, "data")?,
                    }),
                    "hands_lease_requested" => Ok(HandsReply::LeaseRequested {
                        card_id: take_typed(&mut fields, "card_id")?,
                        bundle_id: take_typed(&mut fields, "bundle_id")?,
                        waiting: take_typed(&mut fields, "waiting")?,
                    }),
                    "hands_lease_list" => Ok(HandsReply::LeaseList {
                        leases: take_typed(&mut fields, "leases")?,
                    }),
                    _ => decode_pane_or_unknown_reply(kind, fields),
                }
            }
        }

        deserializer.deserialize_map(HandsReplyVisitor)
    }
}
