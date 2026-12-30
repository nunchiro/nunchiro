//! What an edit changes in a file with rights, as the lines of its card, or why no card can show it.
use crate::{ledger::redact_secrets, queue::journal::Event, start_secrets};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MAX_CHANGES: usize = 40;
const MAX_VALUE: usize = 300;
/// Both texts as JSON. The queue takes a request of 64 KiB, and the path of the file is in it too.
const MAX_CARD: usize = 48 * 1024;
const SECRET: &str = "a card cannot show it, because a secret can stand in it";

/// The changed values before and after the edit, one line each, and the digest of its exact resulting bytes.
pub fn shown(
    tool: &str,
    input: &Value,
    text: &str,
) -> Result<(String, String, String), &'static str> {
    let edits = match tool {
        "Edit" => std::slice::from_ref(input),
        "MultiEdit" => input["edits"].as_array().map_or(&[][..], Vec::as_slice),
        _ => return Err("a card can show only an Edit or MultiEdit of a file that is there"),
    };
    let mut new = text.to_string();
    for edit in edits {
        let (Some(from), Some(to)) = (edit["old_string"].as_str(), edit["new_string"].as_str())
        else {
            return Err("the edit cannot be read");
        };
        if secret(from) || secret(to) {
            return Err(SECRET);
        }
        let times = new.matches(from).count();
        if from.is_empty() || times == 0 || times > 1 && edit["replace_all"] != true {
            return Err("its old text does not stand exactly once in the file");
        }
        new = new.replace(from, to);
    }
    let result = crate::library::scan::sha256_hex(new.as_bytes());
    let ((before, mut old), (after, mut new)) = (values(text)?, values(&new)?);
    containers("", &before, &after, &mut old, &mut new)?;
    let mut places: Vec<&String> = old.keys().chain(new.keys()).collect();
    places.retain(|place| old.get(*place) != new.get(*place));
    places.sort();
    places.dedup();
    if places.is_empty() {
        return Err("it changes no value");
    }
    if places.len() > MAX_CHANGES {
        return Err("it changes too many values for a card");
    }
    let lines = |of: &BTreeMap<String, String>| {
        let line = |place: &&String| Some(line(place, of.get(*place)?));
        let lines: Result<Vec<_>, _> = places.iter().filter_map(line).collect();
        lines.map(|all| all.join("\n"))
    };
    let (old, new) = (lines(&old)?, lines(&new)?);
    if json!([old, new]).to_string().len() > MAX_CARD {
        return Err("it changes too much for a card");
    }
    Ok((old, new, result))
}

/// Each value of a JSON text by its place, a JSON pointer.
fn values(text: &str) -> Result<(Value, BTreeMap<String, String>), &'static str> {
    let root: Value =
        serde_json::from_str(text).map_err(|_| "the file is no JSON, or would be none")?;
    let mut all = BTreeMap::new();
    // The parser keeps the last of two equal keys, so the card would hide the other.
    if members("", &root, &mut all) != colons(text) {
        return Err("a key stands twice in it");
    }
    Ok((root, all))
}
/// A container that changes kind is one whole old/new value, rather than indistinguishable child pointers.
fn containers(
    place: &str,
    old: &Value,
    new: &Value,
    before: &mut BTreeMap<String, String>,
    after: &mut BTreeMap<String, String>,
) -> Result<(), &'static str> {
    let below = |key: &str| format!("{place}/{}", key.replace('~', "~0").replace('/', "~1"));
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            for (key, value) in a {
                if let Some(next) = b.get(key) {
                    containers(&below(key), value, next, before, after)?;
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for (n, (value, next)) in a.iter().zip(b).enumerate() {
                containers(&below(&n.to_string()), value, next, before, after)?;
            }
        }
        _ if old.is_object() || old.is_array() || new.is_object() || new.is_array() => {
            if secret_members(old) || secret_members(new) {
                return Err(SECRET);
            }
            let prefix = format!("{place}/");
            for (all, value) in [(before, old), (after, new)] {
                all.retain(|key, _| key != place && !key.starts_with(&prefix));
                all.insert(place.into(), value.to_string());
            }
        }
        _ => {}
    }
    Ok(())
}
/// Whole containers must not hide a secret key below the line's pointer.
fn secret_members(value: &Value) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .any(|(key, value)| secret_key(key) || secret_members(value)),
        Value::Array(list) => list.iter().any(secret_members),
        _ => false,
    }
}
/// Adds what stands at `place` to `all`, and counts the members of its objects.
fn members(place: &str, value: &Value, all: &mut BTreeMap<String, String>) -> usize {
    let below = |key: &str| format!("{place}/{}", key.replace('~', "~0").replace('/', "~1"));
    match value {
        Value::Object(map) if !map.is_empty() => {
            let inner = map.iter().map(|(key, v)| members(&below(key), v, all));
            map.len() + inner.sum::<usize>()
        }
        Value::Array(list) if !list.is_empty() => {
            let inner = list.iter().enumerate();
            inner
                .map(|(n, v)| members(&below(&n.to_string()), v, all))
                .sum()
        }
        _ => {
            all.insert(place.into(), value.to_string());
            0
        }
    }
}
/// The colons outside of strings: a JSON text has one for each member of an object.
fn colons(text: &str) -> usize {
    let (mut inside, mut escaped, mut count) = (false, false, 0);
    for byte in text.bytes() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => inside = !inside,
            b':' if !inside => count += 1,
            _ => {}
        }
    }
    count
}

/// One line of the card. No sign looks like another one: a letter outside ASCII stands as its code, and so do the signs
/// in a key that would look like the end of the key.
fn line(place: &str, value: &str) -> Result<String, &'static str> {
    if place.split('/').any(secret_key) || secret(value) {
        return Err(SECRET);
    }
    let coded = |text: &str, also: &str| {
        let plain = |c: char| (c == ' ' || c.is_ascii_graphic()) && !also.contains(c);
        let code = |c: char| match plain(c) {
            true => c.to_string(),
            false => c
                .encode_utf16(&mut [0; 2])
                .iter()
                .map(|u| format!("\\u{u:04x}"))
                .collect(),
        };
        text.chars().map(code).collect::<String>()
    };
    let (place, value) = (coded(place, ":\\"), coded(value, ""));
    if place.len().max(value.len()) > MAX_VALUE {
        return Err("a value in it is too long for a card");
    }
    Ok(format!("{place}: {value}"))
}
/// Whether the log masker would change `text`.
fn secret(text: &str) -> bool {
    redact_secrets(text) != text || start_secrets::has_url_password(text)
}
/// Whether the masker, the event filter or the start's list takes `key` for the name of a secret.
fn secret_key(key: &str) -> bool {
    let event = Event::new(String::new(), String::new(), json!({key: 0}));
    start_secrets::is_secret(key)
        || secret(&format!("{key}: value"))
        || !event.is_ok_and(|e| e.payload.get(key).is_some())
}
