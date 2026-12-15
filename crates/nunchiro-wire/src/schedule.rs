//! Domain sub-enum for scheduled runs and lead schedule proposals (ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification and flat-wire
//! `"op"` `Serialize`/`Deserialize` preserving exact `serde::de::Error::unknown_variant` wording.
use crate::flat::{read_unique_map, take_default, take_opt, take_typed};
use nunchiro_vocab::{
    AccessRow, AgentAccess, AgentKind, HUMAN_ONLY, HomeLockedAccess, LockKind, ResponseFilter,
};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map as JsonMap, Value};
use std::fmt;
use std::path::PathBuf;

/// Exact list of valid `op` discriminator values for `ScheduleReq`.
pub const SCHEDULE_ALL_OPS: &[&str] = &[
    "schedule_list",
    "schedule_add",
    "schedule_remove",
    "schedule_run_now",
    "schedule_pause",
    "schedule_precheck",
    "schedule_propose",
    "schedule_change",
];

/// Ticket 992: how much a task needs. Ordered, so Auto's upper limit is a `min`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "TeamLevel"))]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Light,
    Standard,
    Deep,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Light, Level::Standard, Level::Deep];

    pub fn word(self) -> &'static str {
        match self {
            Level::Light => "light",
            Level::Standard => "standard",
            Level::Deep => "deep",
        }
    }

    pub fn parse(word: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|l| l.word() == word)
    }
}

/// What a schedule starts: the owner's closed choice, never a raw `StartSession`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "ScheduleRun"))]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub kind: AgentKind,
    pub project: PathBuf,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Ticket 981: what the session is told when it starts. `None`: the session only opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Ticket 981: the teammate (team.rs id) that does the task. Its folder, agent, name and brief are read at each
    /// fire; `kind`, `project` and `label` here are what they were when the schedule was made, for the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teammate: Option<String>,
    /// Ticket 992: the level the teammate's seat opens at for this task (team.rs `open_seat`). Absent asks none and
    /// is not written, so an entry from before levels keeps its MAC. Never stored for a teammate that leads its place
    /// (look 11-17 v8: its seat is not replaced for a scheduled run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
}

/// Request sub-enum for schedule CRUD, execution, precheck, and lead proposals.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)]
pub enum ScheduleReq {
    /// V2.5-11 (needs 136): scheduled runs, owner only (`schedule`).
    ScheduleList,
    ScheduleAdd {
        run: Run,
        /// Local `HH:MM`, or `YYYY-MM-DD HH:MM` for a once-schedule with a date.
        at: String,
        #[serde(default)]
        daily: bool,
        /// Ticket 991 C3: the schedule this one replaces (Edit), in the same write; `None` adds a new one. Ticket 993:
        /// the edited entry keeps the replaced one's switch (`paused`), and its last run unless that failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replace: Option<String>,
        /// Ticket 993: the days of the week a daily entry runs on (0 Sunday to 6 Saturday, sorted); empty: every day.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        days: Vec<u8>,
    },
    ScheduleRemove {
        id: String,
    },
    /// Ticket 993: the entry runs once now, also when it is switched off; its next time does not move. Owner only.
    ScheduleRunNow {
        id: String,
    },
    /// Ticket 993: switches an entry off (`paused`) or on again. Owner only.
    SchedulePause {
        id: String,
        paused: bool,
    },
    /// ORCH-2 U4: the command a run of entry `id` must pass first (`nunchiro schedule set <id> --precheck`), run in
    /// the judge's sandbox; empty: none. Owner only.
    SchedulePrecheck {
        id: String,
        command: String,
    },
    /// Ticket 993: the lead of a place proposes a schedule for a teammate of its place, by name
    /// (`nunchiro schedule propose`). `when` is `daily HH:MM`, `weekdays HH:MM`, `weekly <day> HH:MM` or
    /// `once YYYY-MM-DD HH:MM`. Nothing is stored: the user gets a card (`queue::OwnerAsk::Schedule`) and only its
    /// yes adds the entry. Refused to every other caller and to a session that does a scheduled run.
    SchedulePropose {
        who: String,
        when: String,
        task: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<Level>,
    },
    /// Ticket 993: a lead asks to `pause`, `resume` or `remove` (`change`) a schedule it may read; a card, as above.
    ScheduleChange {
        id: String,
        change: String,
    },
}

const OWNER_LOCAL_LOCKED: AccessRow = HUMAN_ONLY;

const OWNER_LOCAL_OFFLOCK: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const SEAT_LOCAL_LOCKED_HOMELOCK: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::Allow,
    ..HUMAN_ONLY
};

const SEAT_SCHEDULE_LIST: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::Allow,
    response_filter: ResponseFilter::LeadPlace,
    idle_read: true,
    ..HUMAN_ONLY
};

impl ScheduleReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::ScheduleList => "schedule_list",
            Self::ScheduleAdd { .. } => "schedule_add",
            Self::ScheduleRemove { .. } => "schedule_remove",
            Self::ScheduleRunNow { .. } => "schedule_run_now",
            Self::SchedulePause { .. } => "schedule_pause",
            Self::SchedulePrecheck { .. } => "schedule_precheck",
            Self::SchedulePropose { .. } => "schedule_propose",
            Self::ScheduleChange { .. } => "schedule_change",
        }
    }

    /// Exhaustive canonical PascalCase variant name.
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::ScheduleList => "ScheduleList",
            Self::ScheduleAdd { .. } => "ScheduleAdd",
            Self::ScheduleRemove { .. } => "ScheduleRemove",
            Self::ScheduleRunNow { .. } => "ScheduleRunNow",
            Self::SchedulePause { .. } => "SchedulePause",
            Self::SchedulePrecheck { .. } => "SchedulePrecheck",
            Self::SchedulePropose { .. } => "SchedulePropose",
            Self::ScheduleChange { .. } => "ScheduleChange",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::ScheduleList => SEAT_SCHEDULE_LIST,
            Self::ScheduleAdd { .. }
            | Self::ScheduleRemove { .. }
            | Self::SchedulePause { .. }
            | Self::SchedulePrecheck { .. } => OWNER_LOCAL_LOCKED,
            Self::ScheduleRunNow { .. } => OWNER_LOCAL_OFFLOCK,
            Self::SchedulePropose { .. } | Self::ScheduleChange { .. } => {
                SEAT_LOCAL_LOCKED_HOMELOCK
            }
        }
    }

    /// Decode a `ScheduleReq` directly from an already-validated `(op, fields)` map.
    pub fn from_fields<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
    ) -> Result<Self, E> {
        match op {
            "schedule_list" => Ok(ScheduleReq::ScheduleList),
            "schedule_add" => Ok(ScheduleReq::ScheduleAdd {
                run: take_typed(fields, "run")?,
                at: take_typed(fields, "at")?,
                daily: take_default(fields, "daily")?,
                replace: take_opt(fields, "replace")?,
                days: take_default(fields, "days")?,
            }),
            "schedule_remove" => Ok(ScheduleReq::ScheduleRemove {
                id: take_typed(fields, "id")?,
            }),
            "schedule_run_now" => Ok(ScheduleReq::ScheduleRunNow {
                id: take_typed(fields, "id")?,
            }),
            "schedule_pause" => Ok(ScheduleReq::SchedulePause {
                id: take_typed(fields, "id")?,
                paused: take_typed(fields, "paused")?,
            }),
            "schedule_precheck" => Ok(ScheduleReq::SchedulePrecheck {
                id: take_typed(fields, "id")?,
                command: take_typed(fields, "command")?,
            }),
            "schedule_propose" => Ok(ScheduleReq::SchedulePropose {
                who: take_typed(fields, "who")?,
                when: take_typed(fields, "when")?,
                task: take_typed(fields, "task")?,
                level: take_opt(fields, "level")?,
            }),
            "schedule_change" => Ok(ScheduleReq::ScheduleChange {
                id: take_typed(fields, "id")?,
                change: take_typed(fields, "change")?,
            }),
            other => Err(de::Error::unknown_variant(other, SCHEDULE_ALL_OPS)),
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for ScheduleReq {
    fn access(&self) -> AccessRow {
        ScheduleReq::access(self)
    }
}

impl<'de> Deserialize<'de> for ScheduleReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ScheduleReqVisitor;

        impl<'de> Visitor<'de> for ScheduleReqVisitor {
            type Value = ScheduleReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a schedule request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                ScheduleReq::from_fields(&op, &mut fields)
            }
        }

        deserializer.deserialize_map(ScheduleReqVisitor)
    }
}
