//! Domain sub-enum for owner-only per-bot local skill management (`bot_skill*`, ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification (strictly owner-local, off-lock;
//! refused to agent sessions, outside tokens, paired browsers, Hands helpers, and remote peers)
//! and hand-written flat-wire `"op"` `Serialize`/`Deserialize`.
use crate::flat::{read_unique_map, reject_extra, take_default, take_opt_string, take_typed};
use nunchiro_vocab::{AccessRow, HUMAN_ONLY, LockKind};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Exact list of valid `op` discriminator values for `BotSkillReq`.
pub const BOT_SKILL_ALL_OPS: &[&str] = &[
    "bot_skills_list",
    "bot_local_skills_scan",
    "bot_skill_attach",
    "bot_skill_remove",
    "bot_skill_restore_global",
];

/// Whitelisted local skill root identifier; clients never send raw filesystem paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LocalSkillSource {
    Agents,
    Claude,
    Codex,
    Nunchiro,
}

impl LocalSkillSource {
    pub const ALL: &[Self] = &[Self::Agents, Self::Claude, Self::Codex, Self::Nunchiro];

    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Agents => "agents",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Nunchiro => "nunchiro",
        }
    }
}

/// How an attached local skill handles its original global slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SkillAttachMode {
    Copy,
    MoveGlobal,
}

/// One skill currently attached to a specific bot (`<home>/team/<bot_id>/skills/<name>/SKILL.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AttachedBotSkill {
    pub name: String,
    pub bytes: u64,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<LocalSkillSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from_path: Option<String>,
    #[serde(default)]
    pub can_restore_global: bool,
}

/// One disabled global skill currently held in reversible backup (`<home>/disabled-global-skills/`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DisabledGlobalSkill {
    pub source_kind: LocalSkillSource,
    pub name: String,
    pub display_path: String,
    #[serde(default)]
    pub attached_bots: Vec<String>,
    pub moved_at_ms: u64,
}

/// One local skill discovered under a whitelisted user skill root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LocalSkillCandidate {
    pub name: String,
    pub source_kind: LocalSkillSource,
    pub display_path: String,
    pub bytes: u64,
    pub description: String,
    pub is_symlink: bool,
    pub already_attached: bool,
    #[serde(default)]
    pub extra_files_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ineligible_reason: Option<String>,
}

/// Owner-only local request sub-enum for per-bot local skill management.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum BotSkillReq {
    BotSkillsList {
        bot_id: String,
    },
    BotLocalSkillsScan {
        bot_id: Option<String>,
    },
    BotSkillAttach {
        bot_id: String,
        source_kind: LocalSkillSource,
        name: String,
        mode: SkillAttachMode,
    },
    BotSkillRemove {
        bot_id: String,
        name: String,
        restore_global: bool,
    },
    BotSkillRestoreGlobal {
        source_kind: LocalSkillSource,
        name: String,
        bot_id: Option<String>,
    },
}

/// Tagged wire reply for `BotSkillReq`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BotSkillReply {
    BotSkills {
        bot_id: String,
        skills: Vec<AttachedBotSkill>,
        max_skills: usize,
        #[serde(default)]
        disabled_globals: Vec<DisabledGlobalSkill>,
    },
    BotLocalSkills {
        skills: Vec<LocalSkillCandidate>,
        #[serde(default)]
        disabled_globals: Vec<DisabledGlobalSkill>,
    },
    BotSkillRestored {
        source_kind: LocalSkillSource,
        name: String,
        restored_path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skills: Option<Vec<AttachedBotSkill>>,
        #[serde(default)]
        disabled_globals: Vec<DisabledGlobalSkill>,
    },
}

const OWNER_LOCAL_OFFLOCK: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

impl BotSkillReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::BotSkillsList { .. } => "bot_skills_list",
            Self::BotLocalSkillsScan { .. } => "bot_local_skills_scan",
            Self::BotSkillAttach { .. } => "bot_skill_attach",
            Self::BotSkillRemove { .. } => "bot_skill_remove",
            Self::BotSkillRestoreGlobal { .. } => "bot_skill_restore_global",
        }
    }

    /// Co-located exhaustive static access policy: strictly owner-only on this Mac.
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::BotSkillsList { .. }
            | Self::BotLocalSkillsScan { .. }
            | Self::BotSkillAttach { .. }
            | Self::BotSkillRemove { .. }
            | Self::BotSkillRestoreGlobal { .. } => OWNER_LOCAL_OFFLOCK,
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for BotSkillReq {
    fn access(&self) -> AccessRow {
        BotSkillReq::access(self)
    }
}

impl Serialize for BotSkillReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::BotSkillsList { bot_id } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("op", "bot_skills_list")?;
                map.serialize_entry("bot_id", bot_id)?;
                map.end()
            }
            Self::BotLocalSkillsScan { bot_id } => {
                let len = 1 + usize::from(bot_id.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "bot_local_skills_scan")?;
                if let Some(id) = bot_id {
                    map.serialize_entry("bot_id", id)?;
                }
                map.end()
            }
            Self::BotSkillAttach {
                bot_id,
                source_kind,
                name,
                mode,
            } => {
                let mut map = serializer.serialize_map(Some(5))?;
                map.serialize_entry("op", "bot_skill_attach")?;
                map.serialize_entry("bot_id", bot_id)?;
                map.serialize_entry("source_kind", source_kind)?;
                map.serialize_entry("name", name)?;
                map.serialize_entry("mode", mode)?;
                map.end()
            }
            Self::BotSkillRemove {
                bot_id,
                name,
                restore_global,
            } => {
                let len = 3 + usize::from(*restore_global);
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "bot_skill_remove")?;
                map.serialize_entry("bot_id", bot_id)?;
                map.serialize_entry("name", name)?;
                if *restore_global {
                    map.serialize_entry("restore_global", restore_global)?;
                }
                map.end()
            }
            Self::BotSkillRestoreGlobal {
                source_kind,
                name,
                bot_id,
            } => {
                let len = 3 + usize::from(bot_id.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "bot_skill_restore_global")?;
                map.serialize_entry("source_kind", source_kind)?;
                map.serialize_entry("name", name)?;
                if let Some(id) = bot_id {
                    map.serialize_entry("bot_id", id)?;
                }
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for BotSkillReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BotSkillReqVisitor;

        impl<'de> Visitor<'de> for BotSkillReqVisitor {
            type Value = BotSkillReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a bot skill request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                match op.as_str() {
                    "bot_skills_list" => {
                        let bot_id = take_typed(&mut fields, "bot_id")?;
                        reject_extra(&fields, &["op", "bot_id"])?;
                        Ok(BotSkillReq::BotSkillsList { bot_id })
                    }
                    "bot_local_skills_scan" => {
                        let bot_id = take_opt_string(&mut fields, "bot_id")?;
                        reject_extra(&fields, &["op", "bot_id"])?;
                        Ok(BotSkillReq::BotLocalSkillsScan { bot_id })
                    }
                    "bot_skill_attach" => {
                        let bot_id = take_typed(&mut fields, "bot_id")?;
                        let source_kind = take_typed(&mut fields, "source_kind")?;
                        let name = take_typed(&mut fields, "name")?;
                        let mode = take_typed(&mut fields, "mode")?;
                        reject_extra(&fields, &["op", "bot_id", "source_kind", "name", "mode"])?;
                        Ok(BotSkillReq::BotSkillAttach {
                            bot_id,
                            source_kind,
                            name,
                            mode,
                        })
                    }
                    "bot_skill_remove" => {
                        let bot_id = take_typed(&mut fields, "bot_id")?;
                        let name = take_typed(&mut fields, "name")?;
                        let restore_global = take_default(&mut fields, "restore_global")?;
                        reject_extra(&fields, &["op", "bot_id", "name", "restore_global"])?;
                        Ok(BotSkillReq::BotSkillRemove {
                            bot_id,
                            name,
                            restore_global,
                        })
                    }
                    "bot_skill_restore_global" => {
                        let source_kind = take_typed(&mut fields, "source_kind")?;
                        let name = take_typed(&mut fields, "name")?;
                        let bot_id = take_opt_string(&mut fields, "bot_id")?;
                        reject_extra(&fields, &["op", "source_kind", "name", "bot_id"])?;
                        Ok(BotSkillReq::BotSkillRestoreGlobal {
                            source_kind,
                            name,
                            bot_id,
                        })
                    }
                    other => Err(de::Error::unknown_variant(other, BOT_SKILL_ALL_OPS)),
                }
            }
        }

        deserializer.deserialize_map(BotSkillReqVisitor)
    }
}

#[cfg(feature = "schema")]
mod schema_impl {
    use super::{BotSkillReq, LocalSkillSource, SkillAttachMode};
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use serde::Serialize;
    use std::borrow::Cow;

    #[derive(Serialize, JsonSchema)]
    #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
    #[allow(dead_code, clippy::enum_variant_names)]
    pub(super) enum BotSkillReqMirror {
        BotSkillsList {
            bot_id: String,
        },
        BotLocalSkillsScan {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            bot_id: Option<String>,
        },
        BotSkillAttach {
            bot_id: String,
            source_kind: LocalSkillSource,
            name: String,
            mode: SkillAttachMode,
        },
        BotSkillRemove {
            bot_id: String,
            name: String,
            #[serde(default)]
            restore_global: bool,
        },
        BotSkillRestoreGlobal {
            source_kind: LocalSkillSource,
            name: String,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            bot_id: Option<String>,
        },
    }

    impl JsonSchema for BotSkillReq {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("BotSkillReq")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            BotSkillReqMirror::json_schema(generator)
        }
    }
}
