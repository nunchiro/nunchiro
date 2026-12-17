//! What the owner changes in the Mac apps settings, and what the page shows of them.
use nunchiro_vocab::HandsProfile;
use serde::{Deserialize, Serialize};

/// How a bot starts in an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BotStart {
    /// On its own, with one budget per run.
    Auto,
    /// With a request card first.
    Ask,
    /// The bot is taken off the app.
    Remove,
}

/// One change of the sealed Mac app settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MacAppChange {
    Profile {
        bundle_id: String,
        profile: HandsProfile,
    },
    ReadText {
        bundle_id: String,
        on: bool,
    },
    Bot {
        bundle_id: String,
        bot: String,
        start: BotStart,
    },
    /// Forgets one remembered button.
    Forget {
        rule_id: String,
    },
    /// Puts a running app on the list. The helper reads who signed it.
    Add {
        bundle_id: String,
    },
    /// Takes the settings the page showed (`seen` names them), or starts over without any.
    Confirm {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<String>,
    },
}
