//! Compact in-memory storage for canonical UUID keys in `queue.json`'s `seen` set.
use super::{Queue, journal};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// The awake time between two looks at the journal folder (`Instant` stands still while the Mac sleeps, for the hook
/// too): far past the life of a hook that is not held, so one that wrote no file until the second look never will.
const LOOK_EVERY: Duration = Duration::from_secs(600);
const _: () = assert!(LOOK_EVERY.as_millis() > 100 * super::HOOK_BOUND_MS as u128);
/// When the next look is due, and the ids the last one found free.
pub(super) type Looked = Option<(Instant, BTreeSet<SeenKey>)>;

impl Queue {
    /// Drops the ids whose event nothing can bring back: two looks in a row found no journal file and no waiting hook.
    /// One look is not enough: a hook just before its end, or one the last core held, may still write its file.
    pub(super) fn forget_ended(&mut self, dropped: &mut Vec<(SeenKey, u64)>) {
        let now = Instant::now();
        if self.looked.as_ref().is_some_and(|(due, _)| now < *due) {
            return;
        }
        let before = self.looked.take().map(|l| l.1).unwrap_or_default();
        let mut free = BTreeSet::new();
        match journal::waiting(&self.home) {
            Ok(files) => {
                let held: BTreeSet<SeenKey> = files
                    .iter()
                    .chain(self.hook_until.keys())
                    .map(|id| SeenKey::new(id))
                    .collect();
                self.disk.seen.0.retain(|id, at| {
                    if held.contains(id) {
                        return true;
                    }
                    if before.contains(id) {
                        dropped.push((id.clone(), *at));
                        return false;
                    }
                    free.insert(id.clone());
                    true
                });
            }
            Err(e) => eprintln!("hook journal not read, every event id is kept: {e}"),
        }
        self.looked = Some((now + LOOK_EVERY, free));
    }
}

/// Either a canonical lowercase hyphenated UUID stored inline in 16 bytes, or a non-UUID id on the heap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SeenKey {
    Uuid([u8; 16]),
    Other(Box<str>),
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

fn parse_uuid(s: &str) -> Option<[u8; 16]> {
    let b = s.as_bytes();
    if b.len() != 36 || b[8] != b'-' || b[13] != b'-' || b[18] != b'-' || b[23] != b'-' {
        return None;
    }
    let mut out = [0u8; 16];
    let mut src = 0usize;
    for slot in &mut out {
        if matches!(src, 8 | 13 | 18 | 23) {
            src += 1;
        }
        let hi = hex_nibble(b[src])?;
        let lo = hex_nibble(b[src + 1])?;
        *slot = (hi << 4) | lo;
        src += 2;
    }
    Some(out)
}

fn format_uuid(bytes: &[u8; 16]) -> [u8; 36] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = [b'-'; 36];
    let mut dst = 0usize;
    for &byte in bytes {
        if matches!(dst, 8 | 13 | 18 | 23) {
            dst += 1;
        }
        out[dst] = HEX[(byte >> 4) as usize];
        out[dst + 1] = HEX[(byte & 0x0f) as usize];
        dst += 2;
    }
    out
}

impl SeenKey {
    fn new(id: &str) -> Self {
        match parse_uuid(id) {
            Some(bytes) => Self::Uuid(bytes),
            None => Self::Other(id.into()),
        }
    }
    fn as_str_with<'a>(&'a self, buf: &'a mut [u8; 36]) -> &'a str {
        match self {
            Self::Uuid(bytes) => {
                *buf = format_uuid(bytes);
                std::str::from_utf8(buf).unwrap_or("")
            }
            Self::Other(s) => s,
        }
    }
}

impl Ord for SeenKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Uuid(a), Self::Uuid(b)) => a.cmp(b),
            _ => {
                let (mut ba, mut bb) = ([0u8; 36], [0u8; 36]);
                self.as_str_with(&mut ba).cmp(other.as_str_with(&mut bb))
            }
        }
    }
}

impl PartialOrd for SeenKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SeenIds(BTreeMap<SeenKey, u64>);

impl SeenIds {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
    pub(super) fn contains_key(&self, id: &str) -> bool {
        self.0.contains_key(&SeenKey::new(id))
    }
    pub(super) fn insert(&mut self, id: impl AsRef<str>, at: u64) -> Option<u64> {
        self.0.insert(SeenKey::new(id.as_ref()), at)
    }
    pub(super) fn remove(&mut self, id: &str) -> Option<u64> {
        self.0.remove(&SeenKey::new(id))
    }
    pub(super) fn extend(&mut self, items: impl IntoIterator<Item = (SeenKey, u64)>) {
        self.0.extend(items);
    }
    pub(super) fn drop_where(
        &mut self,
        gone: impl Fn(u64) -> bool,
        dropped: &mut Vec<(SeenKey, u64)>,
    ) {
        self.0.retain(|k, v| {
            if gone(*v) {
                dropped.push((k.clone(), *v));
                false
            } else {
                true
            }
        });
    }
    pub(super) fn values(&self) -> impl Iterator<Item = &u64> {
        self.0.values()
    }
    pub(super) fn all_valid(&self) -> bool {
        self.0.keys().all(|k| match k {
            SeenKey::Uuid(_) => true,
            SeenKey::Other(s) => crate::store::valid_id(s),
        })
    }
}

impl Serialize for SeenIds {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        let mut buf = [0u8; 36];
        for (k, v) in &self.0 {
            map.serialize_entry(k.as_str_with(&mut buf), v)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for SeenIds {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MapVisitor;
        impl<'de> serde::de::Visitor<'de> for MapVisitor {
            type Value = SeenIds;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a map of seen event ids to timestamps")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<SeenIds, A::Error> {
                let mut map = BTreeMap::new();
                while let Some((k, v)) = access.next_entry::<std::borrow::Cow<'de, str>, u64>()? {
                    map.insert(SeenKey::new(&k), v);
                }
                Ok(SeenIds(map))
            }
        }
        deserializer.deserialize_map(MapVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_keys_pack_inline_and_other_falls_back() {
        let uuid = "01234567-89ab-4def-8123-abcdef012345";
        assert!(matches!(SeenKey::new(uuid), SeenKey::Uuid(_)));
        let mut buf = [0u8; 36];
        assert_eq!(SeenKey::new(uuid).as_str_with(&mut buf), uuid);

        for other in [
            "ev-lock",
            "01234567-89AB-4def-8123-abcdef012345",
            "bad/id",
            "0123456789ab4def8123abcdef012345",
        ] {
            assert!(
                matches!(SeenKey::new(other), SeenKey::Other(_)),
                "{other} should stay Other"
            );
        }
        let mut ids = SeenIds::default();
        ids.insert(uuid, 1);
        assert!(ids.all_valid());
        ids.insert("bad/id", 2);
        assert!(!ids.all_valid());
    }

    #[test]
    fn json_serialization_and_key_order_match_btree_map() {
        let keys = [
            "ffffffff-ffff-4fff-bfff-ffffffffffff",
            "ev-lock",
            "00000000-0000-4000-8000-000000000000",
            "01234567-89AB-4DEF-8123-ABCDEF012345",
            "a1234567-89ab-4def-8123-abcdef012345",
            "9fffffff-ffff-4fff-8fff-ffffffffffff",
            "zz-custom",
        ];
        let mut seen = SeenIds::default();
        let mut plain = BTreeMap::new();
        for (i, k) in keys.iter().enumerate() {
            seen.insert(*k, 1_000 + i as u64);
            plain.insert((*k).to_string(), 1_000 + i as u64);
        }
        assert_eq!(
            serde_json::to_string(&seen).unwrap(),
            serde_json::to_string(&plain).unwrap()
        );
        let roundtrip: SeenIds =
            serde_json::from_str(&serde_json::to_string(&plain).unwrap()).unwrap();
        assert_eq!(roundtrip, seen);
    }
}
