//! Shared flat-wire `"op"` map serialization/deserialization helpers for domain request enums.
use serde::Serializer;
use serde::de::{self, MapAccess};
use serde::ser::SerializeMap;
use serde_json::{Map as JsonMap, Value};

pub(crate) fn serialize_unit_op<S: Serializer>(
    op: &'static str,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(1))?;
    map.serialize_entry("op", op)?;
    map.end()
}

struct UniqueJsonValue(Value);

impl<'de> serde::Deserialize<'de> for UniqueJsonValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueVisitor;

        impl<'de> de::Visitor<'de> for UniqueVisitor {
            type Value = UniqueJsonValue;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON value without duplicate object keys")
            }

            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::Bool(v)))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::Number(v.into())))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::Number(v.into())))
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                serde_json::Number::from_f64(v)
                    .map(|n| UniqueJsonValue(Value::Number(n)))
                    .ok_or_else(|| de::Error::custom("non-finite float"))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::String(v.to_string())))
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::String(v)))
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::Null))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::Null))
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(UniqueJsonValue(el)) = seq.next_element()? {
                    out.push(el);
                }
                Ok(UniqueJsonValue(Value::Array(out)))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut obj = JsonMap::new();
                while let Some(k) = map.next_key::<String>()? {
                    if obj.contains_key(&k) {
                        return Err(de::Error::custom(format!("duplicate field `{k}`")));
                    }
                    let UniqueJsonValue(v) = map.next_value()?;
                    obj.insert(k, v);
                }
                Ok(UniqueJsonValue(Value::Object(obj)))
            }
        }

        deserializer.deserialize_any(UniqueVisitor)
    }
}

pub fn read_unique_map<'de, A: MapAccess<'de>>(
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
            let UniqueJsonValue(val) = map.next_value()?;
            fields.insert(key, val);
        }
    }
    let tag = tag.ok_or_else(|| de::Error::missing_field(tag_key))?;
    Ok((tag, fields))
}

pub(crate) fn reject_extra<E: de::Error>(
    fields: &JsonMap<String, Value>,
    expected: &'static [&'static str],
) -> Result<(), E> {
    if let Some(extra) = fields.keys().next() {
        return Err(de::Error::unknown_field(extra, expected));
    }
    Ok(())
}

pub fn take_typed<T: serde::de::DeserializeOwned, E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<T, E> {
    let val = fields
        .remove(key)
        .ok_or_else(|| de::Error::missing_field(key))?;
    serde_json::from_value(val).map_err(|e| de::Error::custom(format!("field `{key}`: {e}")))
}

pub fn take_opt<T: serde::de::DeserializeOwned, E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<Option<T>, E> {
    match fields.remove(key) {
        None => Ok(None),
        Some(val) => serde_json::from_value(val)
            .map_err(|e| de::Error::custom(format!("field `{key}`: {e}"))),
    }
}

pub fn take_default<T: serde::de::DeserializeOwned + Default, E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<T, E> {
    match fields.remove(key) {
        None => Ok(T::default()),
        Some(val) => serde_json::from_value(val)
            .map_err(|e| de::Error::custom(format!("field `{key}`: {e}"))),
    }
}

pub fn take_patch<T: serde::de::DeserializeOwned, E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<Option<Option<T>>, E> {
    match fields.remove(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(val) => serde_json::from_value(val)
            .map(|v| Some(Some(v)))
            .map_err(|e| de::Error::custom(format!("field `{key}`: {e}"))),
    }
}

pub(crate) fn take_opt_string<E: de::Error>(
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
