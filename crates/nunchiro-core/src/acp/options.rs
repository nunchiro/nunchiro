//! Model and thinking-level ACP `configOptions` parsing (`category == "model"` and `"thought_level"`)
//! and persisted option lists (`acp-models.json`, `acp-efforts.json`).
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

/// What is read of one agent's list: the same limit `config_options` keeps for a session's model, so a value is never cut.
pub(super) const MODELS_MAX: usize = 500;
pub(super) const MODEL_TEXT_MAX: usize = 100;
pub(super) const MODELS_FILE: &str = "acp-models.json";
pub(super) const EFFORTS_FILE: &str = "acp-efforts.json";

/// Serialises `acp-models.json` and `acp-efforts.json` writers (sessions on the registry lock, sign-ins off it).
static REMEMBER_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn remembered(home: &Path, file: &str) -> BTreeMap<String, Vec<super::AcpModel>> {
    crate::store::read_regular(&home.join(file))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Ticket 994: the models and thinking levels `agent` last reported (a level slot is checked against them when a seat
/// opens with no session to ask yet).
pub(crate) fn reported(home: &Path, agent: &str) -> (Vec<super::AcpModel>, Vec<super::AcpModel>) {
    let of = |file| remembered(home, file).remove(agent).unwrap_or_default();
    (of(MODELS_FILE), of(EFFORTS_FILE))
}

fn remember(home: &Path, file: &str, agent: &str, models: &[super::AcpModel]) {
    let Ok(_write) = REMEMBER_WRITE.lock() else {
        return;
    };
    let mut all = remembered(home, file);
    if all.get(agent).map_or(&[][..], Vec::as_slice) == models {
        return;
    }
    if models.is_empty() {
        all.remove(agent);
    } else {
        all.insert(agent.into(), models.to_vec());
    }
    let written = serde_json::to_vec(&all)
        .map_err(|e| e.to_string())
        .and_then(|bytes| {
            crate::store::write_capped(&home.join(file), &bytes, crate::store::READ_MAX)
        });
    if let Err(error) = written {
        eprintln!("acp models of {agent} not remembered: {error}");
    }
}

/// Extracts and persists the `model` and `thought_level` options from an ACP `configOptions` array.
pub(super) fn remember_options(
    home: &Path,
    agent: &str,
    options: &Value,
) -> (Option<ModelOption>, Option<ModelOption>) {
    let models = select_option(options, "model");
    let efforts = select_option(options, "thought_level");
    for (file, option) in [(MODELS_FILE, &models), (EFFORTS_FILE, &efforts)] {
        let list = option.as_ref().map_or(&[][..], |o| &o.models[..]);
        remember(home, file, agent, list);
    }
    (models, efforts)
}

/// Ticket 358: an agent's model option and its choices.
pub(super) struct ModelOption {
    pub(super) id: String,
    pub(super) models: Vec<super::AcpModel>,
}

/// The first select option of `category` (`model`, or ticket 994's `thought_level`) and its choices, flat or in groups;
/// `None` when it offers none. After t3code runtimeModel.ts `findModelConfigOption` and
/// `collectSessionConfigOptionValues` (behaviour only).
pub(super) fn select_option(options: &Value, category: &str) -> Option<ModelOption> {
    let option = options.as_array()?.iter().find(|o| {
        o["category"] == category
            && o["type"] == "select"
            && o["id"]
                .as_str()
                .is_some_and(|id| !id.trim().is_empty() && id.len() <= 256)
    })?;
    let mut models: Vec<super::AcpModel> = Vec::new();
    for entry in option["options"]
        .as_array()?
        .iter()
        .flat_map(|e| match e["options"].as_array() {
            Some(group) => group.iter().collect::<Vec<_>>(),
            None => vec![e],
        })
    {
        let Some(value) = entry["value"]
            .as_str()
            .filter(|v| !v.is_empty() && v.chars().count() <= MODEL_TEXT_MAX)
        else {
            continue;
        };
        if models.len() < MODELS_MAX && !models.iter().any(|m| m.value == value) {
            let name = entry["name"].as_str().filter(|n| !n.trim().is_empty());
            models.push(super::AcpModel {
                value: value.into(),
                label: name.unwrap_or(value).chars().take(MODEL_TEXT_MAX).collect(),
            });
        }
    }
    (!models.is_empty()).then(|| ModelOption {
        id: option["id"].as_str().unwrap_or_default().into(),
        models,
    })
}

/// OD28-01i: the model and thinking level the agent last reported in effect, never ones only asked for; `None`: not
/// reported, or set without the agent saying what it runs on now. `Session::model` and `effort` show them.
#[derive(Default)]
pub(super) struct InEffect {
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
}

impl InEffect {
    pub(super) fn part(&mut self, effort: bool) -> &mut Option<String> {
        if effort {
            &mut self.effort
        } else {
            &mut self.model
        }
    }
    pub(super) fn is(&self, effort: bool, value: &str) -> bool {
        (if effort { &self.effort } else { &self.model }).as_deref() == Some(value)
    }
    /// Takes what a config list says (categories `model` and `thought_level`; the first option of one counts, as in
    /// `select_option`); a part the list leaves out stays as it was.
    pub(super) fn read(&mut self, options: &Value) {
        for o in options.as_array().into_iter().flatten().rev() {
            let value = o["currentValue"]
                .as_str()
                .map(|v| v.chars().take(100).collect::<String>());
            match o["category"].as_str() {
                Some("model") => self.model = value,
                Some("thought_level") => self.effort = value,
                _ => {}
            }
        }
    }
}
