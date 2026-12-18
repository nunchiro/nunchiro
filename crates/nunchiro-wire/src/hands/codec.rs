//! Shared flat-wire JSON map helpers for the hands wire codecs.
use serde::Serializer;
use serde::de::{self, MapAccess};
use serde::ser::SerializeMap;
use serde_json::{Map as JsonMap, Value};

pub(super) fn serialize_unit_op<S: Serializer>(
    op: &'static str,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(1))?;
    map.serialize_entry("op", op)?;
    map.end()
}

pub(super) fn read_unique_map<'de, A: MapAccess<'de>>(
    mut map: A,
    tag_key: &'static str,
) -> Result<(String, JsonMap<String, Value>), A::Error> {
    let mut tag: Option<String> = None;
    let mut fields = JsonMap::new();
    while let Some(key) = map.next_key::<String>()? {
        if key == tag_key {
            if tag.is_some() {
                return Err(de::Error::duplicate_field(tag_key));
            }
            tag = Some(map.next_value::<String>()?);
        } else {
            if fields.contains_key(&key) {
                return Err(de::Error::custom(format!("duplicate field `{key}`")));
            }
            let val = map.next_value::<Value>()?;
            fields.insert(key, val);
        }
    }
    let tag = tag.ok_or_else(|| de::Error::missing_field(tag_key))?;
    Ok((tag, fields))
}

pub(super) fn reject_extra<E: de::Error>(
    fields: &JsonMap<String, Value>,
    expected: &'static [&'static str],
) -> Result<(), E> {
    if let Some(extra) = fields.keys().next() {
        return Err(de::Error::unknown_field(extra, expected));
    }
    Ok(())
}

pub(super) fn take_typed<T: serde::de::DeserializeOwned, E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<T, E> {
    let val = fields
        .remove(key)
        .ok_or_else(|| de::Error::missing_field(key))?;
    serde_json::from_value(val).map_err(|e| de::Error::custom(format!("field `{key}`: {e}")))
}

pub(super) fn take_opt_typed<T: serde::de::DeserializeOwned, E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<Option<T>, E> {
    match fields.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(val) => serde_json::from_value(val)
            .map(Some)
            .map_err(|e| de::Error::custom(format!("field `{key}`: {e}"))),
    }
}

pub(super) fn take_opt_string<E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<Option<String>, E> {
    match fields.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(de::Error::custom(format!(
            "invalid type for field `{key}`: expected string or null"
        ))),
    }
}

/// Only an omitted selector can mean "all". Null or whitespace cannot widen a revoke.
pub(super) fn revoke_selector<E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<Option<String>, E> {
    match fields.remove(key) {
        None => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s)),
        Some(_) => Err(de::Error::custom(format!(
            "expected a nonblank string for `{key}`"
        ))),
    }
}
