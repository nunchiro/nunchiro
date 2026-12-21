//! Owner library operations and the closed set of agent-proposable preferences.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    #[default]
    Balanced,
    Save,
    OnePlan,
    AllPlans,
    QualityBoost,
}

impl Style {
    pub fn word(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::Save => "save",
            Self::OnePlan => "one-plan",
            Self::AllPlans => "all-plans",
            Self::QualityBoost => "quality-boost",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "key", deny_unknown_fields)]
pub enum ConfigProposal {
    #[serde(rename = "team.style")]
    Style { value: Style, why: String },
    #[serde(rename = "roles.model")]
    ModelAdopt {
        role: String,
        harness: String,
        model: String,
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum LibraryReq {
    List {
        project: Option<PathBuf>,
    },
    Stage {
        path: PathBuf,
    },
    Apply {
        item: String,
        expected: String,
    },
    Dismiss {
        item: String,
    },
    Bot {
        id: String,
    },
    Delegate {
        id: String,
        project: PathBuf,
        expected: String,
        enabled: bool,
    },
    Simulate {
        project: PathBuf,
    },
    ForgetPace,
    ModelIntel,
    ModelScout {
        model: String,
        #[serde(default)]
        refresh: bool,
    },
    ModelIgnore {
        model: String,
    },
    ModelOutcome {
        model: String,
        cohort: String,
        level: String,
        outcome: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept_pct: Option<u8>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_boost_round_trip() {
        let json = r#""quality-boost""#;
        let style: Style = serde_json::from_str(json).unwrap();
        assert_eq!(style.word(), "quality-boost");
        assert_eq!(serde_json::to_string(&style).unwrap(), json);
    }
}
