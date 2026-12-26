//! Domain sub-enum for the skills that a role carries (`role_skill*`, ADR 0002, ADR 0004), with its access rows and the
//! hand-written flat `"op"` form of the wire.
use crate::flat::{read_unique_map, reject_extra, take_default, take_opt, take_typed};
use nunchiro_vocab::{AccessRow, AgentAccess, HUMAN_ONLY, LockKind, OwnerAccess};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeSet, fmt};

/// Exact list of valid `op` discriminator values for `RoleSkillReq`.
pub const ROLE_SKILL_ALL_OPS: &[&str] = &["role_skill_read", "role_skills"];
pub const MAX_ALWAYS: usize = 3;
pub const MAX_WHEN_NEEDED: usize = 8;

/// One chosen skill: its name and the hash of the copy the core keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RolePin {
    pub name: String,
    /// Empty only in a request, for a skill the user just picked.
    #[serde(default)]
    pub sha256: String,
}

/// The two lists of a role, flat in its row of `roles.json`. An older build drops them when it writes that file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RoleSkills {
    #[serde(
        rename = "skills_always",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub always: Vec<RolePin>,
    #[serde(
        rename = "skills_when_needed",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub when_needed: Vec<RolePin>,
}

impl RoleSkills {
    pub fn is_empty(&self) -> bool {
        self.always.is_empty() && self.when_needed.is_empty()
    }

    pub fn pins(&self) -> impl Iterator<Item = &RolePin> {
        self.always.iter().chain(&self.when_needed)
    }

    /// Few, and each once.
    pub fn check(&self) -> Result<(), String> {
        if self.always.len() > MAX_ALWAYS || self.when_needed.len() > MAX_WHEN_NEEDED {
            return Err(format!(
                "a role can carry {MAX_ALWAYS} skills \"always\" and {MAX_WHEN_NEEDED} \"when needed\""
            ));
        }
        let mut names = BTreeSet::new();
        match self.pins().find(|p| !names.insert(&p.name)) {
            Some(twice) => Err(format!("skill \"{}\" is chosen twice", twice.name)),
            None => Ok(()),
        }
    }
}

/// Local-only request sub-enum for the skills of a role.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum RoleSkillReq {
    /// A skill of the role that the calling session has a seat in, or one of its files, from the kept copy.
    RoleSkillRead { name: String, file: Option<String> },
    /// The owner window's only. `preview`: what the lists in `skills` hold and how much of a message they take (absent:
    /// the role's own lists). `set`: puts them on the role and keeps their text; `seen` are the lists the window showed
    /// before. A skill without a hash is a new pick. `choices`: every skill of the user's own folders, to pick from.
    RoleSkills {
        operation: String,
        role: String,
        skills: Option<RoleSkills>,
        seen: RoleSkills,
    },
}

impl RoleSkillReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::RoleSkillRead { .. } => "role_skill_read",
            Self::RoleSkills { .. } => "role_skills",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002). No `_` wildcard arm.
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::RoleSkillRead { .. } => AccessRow {
                agent_session: AgentAccess::AllowWithCheck,
                lock_kind: LockKind::OffLock,
                ..HUMAN_ONLY
            },
            Self::RoleSkills { .. } => AccessRow {
                owner: OwnerAccess::WindowOnly,
                lock_kind: LockKind::OffLock,
                ..HUMAN_ONLY
            },
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for RoleSkillReq {
    fn access(&self) -> AccessRow {
        RoleSkillReq::access(self)
    }
}

impl Serialize for RoleSkillReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("op", self.op_name())?;
        match self {
            Self::RoleSkillRead { name, file } => {
                map.serialize_entry("name", name)?;
                map.serialize_entry("file", file)?;
            }
            Self::RoleSkills {
                operation,
                role,
                skills,
                seen,
            } => {
                map.serialize_entry("operation", operation)?;
                map.serialize_entry("role", role)?;
                map.serialize_entry("skills", skills)?;
                map.serialize_entry("seen", seen)?;
            }
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for RoleSkillReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RoleSkillReqVisitor;

        impl<'de> Visitor<'de> for RoleSkillReqVisitor {
            type Value = RoleSkillReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a role skill request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                match op.as_str() {
                    "role_skill_read" => {
                        let name = take_typed(&mut fields, "name")?;
                        let file = take_opt(&mut fields, "file")?;
                        reject_extra(&fields, &["op", "name", "file"])?;
                        Ok(RoleSkillReq::RoleSkillRead { name, file })
                    }
                    "role_skills" => {
                        let operation = take_typed(&mut fields, "operation")?;
                        let role = take_typed(&mut fields, "role")?;
                        let skills = take_opt(&mut fields, "skills")?;
                        let seen = take_default(&mut fields, "seen")?;
                        reject_extra(&fields, &["op", "operation", "role", "skills", "seen"])?;
                        Ok(RoleSkillReq::RoleSkills {
                            operation,
                            role,
                            skills,
                            seen,
                        })
                    }
                    other => Err(de::Error::unknown_variant(other, ROLE_SKILL_ALL_OPS)),
                }
            }
        }

        deserializer.deserialize_map(RoleSkillReqVisitor)
    }
}

#[cfg(feature = "schema")]
mod schema_impl {
    use super::{RoleSkillReq, RoleSkills};
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use serde::Serialize;
    use std::borrow::Cow;

    #[derive(Serialize, JsonSchema)]
    #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
    #[allow(dead_code, clippy::enum_variant_names)]
    pub(super) enum RoleSkillReqMirror {
        RoleSkillRead {
            name: String,
            #[serde(default)]
            file: Option<String>,
        },
        RoleSkills {
            operation: String,
            role: String,
            #[serde(default)]
            skills: Option<RoleSkills>,
            #[serde(default)]
            seen: RoleSkills,
        },
    }

    impl JsonSchema for RoleSkillReq {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("RoleSkillReq")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            RoleSkillReqMirror::json_schema(generator)
        }
    }
}
