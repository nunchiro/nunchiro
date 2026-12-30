//! A bot's group on the Bots page, in `team/<id>/group.json`: `bots.json` keeps its shape, so an older core reads it.
use super::{Bot, groups};
use crate::store;
use crate::templates::TemplateGroup;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, path::Path};

pub(super) const FILE: &str = "group.json";

/// The group a bot was made with.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct First {
    v: u32,
    pub(super) group: TemplateGroup,
    /// The name of the own group that the bot had where it was exported. The bot is in `group`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) own: Option<String>,
}

/// The one write of the file, when the bot is made.
pub(super) fn save(dir: &Path, group: TemplateGroup, own: Option<String>) -> Result<(), String> {
    let bytes =
        serde_json::to_vec_pretty(&First { v: 1, group, own }).map_err(|e| e.to_string())?;
    store::atomic_write(&dir.join(FILE), &bytes)
}

/// Reads a file that this core writes, exactly as it writes it. Serde alone also takes a list in the place of an object
/// with field names, and the last one of two equal keys.
pub(crate) fn strict<T: Serialize + DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    let text = nunchiro_wire::flat::unique_from_slice(bytes).ok()?;
    let read: T = serde_json::from_value(text.clone()).ok()?;
    (serde_json::to_value(&read).ok()? == text).then_some(read)
}

/// By bot id. A bot without one, or with one this build does not know, is left out.
pub(super) fn read_all(home: &Path, bots: &[Bot]) -> BTreeMap<String, First> {
    let read = |id: &str| -> Option<First> {
        let bytes = store::read_regular(&home.join("team").join(id).join(FILE)).ok()?;
        let mut first: First = strict(&bytes)?;
        first.own = first.own.filter(|name| groups::valid_name(name));
        (first.v == 1).then_some(first)
    };
    (bots.iter())
        .filter_map(|b| Some((b.id.clone(), read(&b.id)?)))
        .collect()
}
