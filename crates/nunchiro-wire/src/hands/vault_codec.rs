//! Flat-wire codecs of saved sign-ins. No message here has a field that could hold a password, a code or its key.
use super::codec::{reject_extra, serialize_unit_op, take_opt_string, take_opt_typed, take_typed};
use super::{HandsReply, HandsReq, live_codec};
use serde::Serializer;
use serde::de;
use serde::ser::SerializeMap;
use serde_json::{Map as JsonMap, Value};

pub(super) fn serialize_vault_req<S: Serializer>(
    req: &HandsReq,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match req {
        HandsReq::FillRequest {
            bundle_id,
            snapshot_id,
            index,
            kind,
            note,
        } => {
            let len = 5 + usize::from(note.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", req.op_name())?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.serialize_entry("snapshot_id", snapshot_id)?;
            map.serialize_entry("index", index)?;
            map.serialize_entry("kind", kind)?;
            if let Some(n) = note {
                map.serialize_entry("note", n)?;
            }
            map.end()
        }
        HandsReq::FillAllow { card_id, item } => {
            fields(req, serializer, &[("card_id", card_id), ("item", item)])
        }
        HandsReq::SecretSheet {
            session_id,
            bundle_id,
        } => fields(
            req,
            serializer,
            &[("session_id", session_id), ("bundle_id", bundle_id)],
        ),
        HandsReq::SecretSheetState { sheet } => fields(req, serializer, &[("sheet", sheet)]),
        HandsReq::CodePanel {
            session_id,
            bundle_id,
            item,
        } => fields(
            req,
            serializer,
            &[
                ("session_id", session_id),
                ("bundle_id", bundle_id),
                ("item", item),
            ],
        ),
        HandsReq::VaultList { card_id: Some(id) } => fields(req, serializer, &[("card_id", id)]),
        HandsReq::VaultList { card_id: None } | HandsReq::VaultWipe => {
            serialize_unit_op(req.op_name(), serializer)
        }
        HandsReq::VaultRemove { id } => fields(req, serializer, &[("id", id)]),
        other => live_codec::serialize_live_req(other, serializer),
    }
}

fn fields<S: Serializer>(
    req: &HandsReq,
    serializer: S,
    entries: &[(&str, &String)],
) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(1 + entries.len()))?;
    map.serialize_entry("op", req.op_name())?;
    for (key, value) in entries {
        map.serialize_entry(key, value)?;
    }
    map.end()
}

pub(super) fn decode_vault_req<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<HandsReq, E> {
    let req = match op {
        "hands_fill_request" => HandsReq::FillRequest {
            bundle_id: take_typed(fields, "bundle_id")?,
            snapshot_id: take_typed(fields, "snapshot_id")?,
            index: take_typed(fields, "index")?,
            kind: take_typed(fields, "kind")?,
            note: take_opt_string(fields, "note")?,
        },
        "hands_fill_allow" => HandsReq::FillAllow {
            card_id: take_typed(fields, "card_id")?,
            item: take_typed(fields, "item")?,
        },
        "hands_secret_sheet" => HandsReq::SecretSheet {
            session_id: take_typed(fields, "session_id")?,
            bundle_id: take_typed(fields, "bundle_id")?,
        },
        "hands_secret_sheet_state" => HandsReq::SecretSheetState {
            sheet: take_typed(fields, "sheet")?,
        },
        "hands_code_panel" => HandsReq::CodePanel {
            session_id: take_typed(fields, "session_id")?,
            bundle_id: take_typed(fields, "bundle_id")?,
            item: take_typed(fields, "item")?,
        },
        "hands_vault_list" => HandsReq::VaultList {
            card_id: take_opt_string(fields, "card_id")?,
        },
        "hands_vault_remove" => HandsReq::VaultRemove {
            id: take_typed(fields, "id")?,
        },
        "hands_vault_wipe" => HandsReq::VaultWipe,
        other => return live_codec::decode_live_req(other, fields),
    };
    reject_extra(
        fields,
        &[
            "op",
            "bundle_id",
            "snapshot_id",
            "index",
            "kind",
            "note",
            "card_id",
            "item",
            "session_id",
            "sheet",
            "id",
        ],
    )?;
    Ok(req)
}

pub(super) fn serialize_vault_reply<S: Serializer>(
    reply: &HandsReply,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match reply {
        HandsReply::VaultList { items } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("type", "hands_vault_list")?;
            map.serialize_entry("items", items)?;
            map.end()
        }
        HandsReply::SecretSheet { sheet, state, item } => {
            let mut map = serializer.serialize_map(Some(3 + usize::from(item.is_some())))?;
            map.serialize_entry("type", "hands_secret_sheet")?;
            map.serialize_entry("sheet", sheet)?;
            map.serialize_entry("state", state)?;
            if let Some(i) = item {
                map.serialize_entry("item", i)?;
            }
            map.end()
        }
        other => live_codec::serialize_live_reply(other, serializer),
    }
}

pub(super) fn decode_vault_reply<E: de::Error>(
    kind: &str,
    fields: &mut JsonMap<String, Value>,
) -> Option<Result<HandsReply, E>> {
    Some(match kind {
        "hands_vault_list" => {
            take_typed(fields, "items").map(|items| HandsReply::VaultList { items })
        }
        "hands_secret_sheet" => (|| {
            Ok(HandsReply::SecretSheet {
                sheet: take_typed(fields, "sheet")?,
                state: take_typed(fields, "state")?,
                item: take_opt_typed(fields, "item")?,
            })
        })(),
        other => return live_codec::decode_live_reply(other, fields),
    })
}
