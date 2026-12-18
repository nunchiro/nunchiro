//! Closed Layer 2 `HandVerb` wire enum and strict deserialization.
use super::codec::{read_unique_map, reject_extra, take_opt_typed, take_typed};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

/// Exact list of valid `verb` discriminator values for `HandVerb`.
const HAND_VERBS: &[&str] = &[
    "apps",
    "windows",
    "snapshot",
    "highlight",
    "press",
    "set_value",
    "select",
    "menu",
    "scroll",
    "screenshot",
    "handoff",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum HighlightCue {
    Look,
    ClickHere,
    TypeHere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BatchStatus {
    Executed,
    Stopped,
    NotRun,
    MayHaveRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "verb", rename_all = "snake_case", deny_unknown_fields)]
pub enum BatchStep {
    Press { index: u32 },
    SetValue { index: u32, text: String },
    Select { index: u32, option: String },
}

impl From<BatchStep> for HandVerb {
    fn from(step: BatchStep) -> Self {
        match step {
            BatchStep::Press { index } => Self::Press { index },
            BatchStep::SetValue { index, text } => Self::SetValue { index, text },
            BatchStep::Select { index, option } => Self::Select { index, option },
        }
    }
}

/// Closed Layer 2 `AXUIElement` verb set (zero raw coordinates, zero keystroke synthesis,
/// zero `CGVirtualDisplay`, zero foreground pointer hijack).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "verb", rename_all = "snake_case", deny_unknown_fields)]
pub enum HandVerb {
    Apps,
    Windows {
        app: String,
    },
    Snapshot {
        window: String,
        #[serde(default)]
        tree: bool,
    },
    Highlight {
        index: u32,
        cue: HighlightCue,
    },
    Press {
        index: u32,
    },
    SetValue {
        index: u32,
        text: String,
    },
    Select {
        index: u32,
        option: String,
    },
    Menu {
        path: Vec<String>,
    },
    Scroll {
        down: bool,
    },
    Screenshot {
        window: String,
    },
    Handoff {
        reason: String,
    },
}

impl<'de> Deserialize<'de> for HandVerb {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HandVerbVisitor;

        impl<'de> Visitor<'de> for HandVerbVisitor {
            type Value = HandVerb;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a closed HandVerb JSON object with a `verb` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (verb, mut fields) = read_unique_map(map, "verb")?;
                match verb.as_str() {
                    "apps" => {
                        reject_extra(&fields, &["verb"])?;
                        Ok(HandVerb::Apps)
                    }
                    "windows" => {
                        let app = take_typed(&mut fields, "app")?;
                        reject_extra(&fields, &["verb", "app"])?;
                        Ok(HandVerb::Windows { app })
                    }
                    "snapshot" => {
                        let window = take_typed(&mut fields, "window")?;
                        let tree = take_opt_typed(&mut fields, "tree")?.unwrap_or(false);
                        reject_extra(&fields, &["verb", "window", "tree"])?;
                        Ok(HandVerb::Snapshot { window, tree })
                    }
                    "highlight" => {
                        let index = take_typed(&mut fields, "index")?;
                        let raw: String = take_typed(&mut fields, "cue")?;
                        let cue = HighlightCue::deserialize(serde_json::Value::String(raw))
                            .map_err(de::Error::custom)?;
                        reject_extra(&fields, &["verb", "index", "cue"])?;
                        Ok(HandVerb::Highlight { index, cue })
                    }
                    "press" => {
                        let index = take_typed(&mut fields, "index")?;
                        reject_extra(&fields, &["verb", "index"])?;
                        Ok(HandVerb::Press { index })
                    }
                    "set_value" => {
                        let index = take_typed(&mut fields, "index")?;
                        let text = take_typed(&mut fields, "text")?;
                        reject_extra(&fields, &["verb", "index", "text"])?;
                        Ok(HandVerb::SetValue { index, text })
                    }
                    "select" => {
                        let index = take_typed(&mut fields, "index")?;
                        let option = take_typed(&mut fields, "option")?;
                        reject_extra(&fields, &["verb", "index", "option"])?;
                        Ok(HandVerb::Select { index, option })
                    }
                    "menu" => {
                        let path = take_typed(&mut fields, "path")?;
                        reject_extra(&fields, &["verb", "path"])?;
                        Ok(HandVerb::Menu { path })
                    }
                    "scroll" => {
                        let down = take_typed(&mut fields, "down")?;
                        reject_extra(&fields, &["verb", "down"])?;
                        Ok(HandVerb::Scroll { down })
                    }
                    "screenshot" => {
                        let window = take_typed(&mut fields, "window")?;
                        reject_extra(&fields, &["verb", "window"])?;
                        Ok(HandVerb::Screenshot { window })
                    }
                    "handoff" => {
                        let reason = take_typed(&mut fields, "reason")?;
                        reject_extra(&fields, &["verb", "reason"])?;
                        Ok(HandVerb::Handoff { reason })
                    }
                    other => Err(de::Error::unknown_variant(other, HAND_VERBS)),
                }
            }
        }

        deserializer.deserialize_map(HandVerbVisitor)
    }
}

impl HandVerb {
    /// Canonical snake_case verb name matching the wire `verb` tag.
    pub const fn verb_name(&self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::Windows { .. } => "windows",
            Self::Snapshot { .. } => "snapshot",
            Self::Highlight { .. } => "highlight",
            Self::Press { .. } => "press",
            Self::SetValue { .. } => "set_value",
            Self::Select { .. } => "select",
            Self::Menu { .. } => "menu",
            Self::Scroll { .. } => "scroll",
            Self::Screenshot { .. } => "screenshot",
            Self::Handoff { .. } => "handoff",
        }
    }
}
