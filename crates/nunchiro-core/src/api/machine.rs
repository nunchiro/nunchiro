//! Domain sub-enum for paired machines, SSH relay envelopes, placement, and folder probing
//! (ADR 0002, ADR 0004).
//!
//! Kept in `nunchiro-core::api` because envelope variants carry `Box<Request>` and core machine
//! policy/placement payload types (no DTO layer or conversion shims, ADR 0004 §1).
use super::{AgentKind, Request};
use nunchiro_vocab::{
    AccessRow, AgentAccess, HUMAN_ONLY, HomeLockedAccess, LockKind, NestedCheck, OwnerAccess,
    PeerAccess, ResponseFilter, RouteKind, TokenAccess,
};
use nunchiro_wire::flat::{read_unique_map, take_default, take_opt, take_patch, take_typed};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map as JsonMap, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

/// Exact list of valid `op` discriminator values for `MachineReq`.
pub const MACHINE_ALL_OPS: &[&str] = &[
    "remote_service",
    "remote",
    "add_machine",
    "forget_machine",
    "machine_set",
    "machine_list",
    "machine_meta_set",
    "machine_start",
    "machine_settings",
    "role_skills_seen",
    "admit",
    "machine_details",
    "machine_aliases",
    "machine_probe",
    "machine_share",
    "machine_trust",
    "machine_status",
    "health",
    "links",
    "machine_policy",
    "place_explain",
    "place_start",
    "folder_probe",
    "forwarded",
    "store_copy_put",
];

/// Request sub-enum for machines, remote forwarding envelopes, health/links, policy, and placement.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum MachineReq {
    RemoteService {
        restart: bool,
    },
    Remote {
        machine: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<String>,
        request: Box<Request>,
    },
    AddMachine {
        alias: String,
        host: String,
        user: Option<String>,
        port: Option<u32>,
        #[serde(default)]
        replace: bool,
    },
    ForgetMachine {
        alias: String,
    },
    /// The owner's access ceiling and project folders for a listed machine; an omitted field keeps its value and
    /// `projects` replaces the map whole. Applies from the machine's next start.
    MachineSet {
        alias: String,
        #[serde(default)]
        access: Option<crate::machines::MachineAccess>,
        #[serde(default)]
        projects: Option<BTreeMap<PathBuf, PathBuf>>,
    },
    /// SET-2: cached non-SSH read of This Mac and paired environments (owner and sessions).
    MachineList,
    /// SET-2: owner-only metadata edit (`machine-meta.v2.json`) for This Mac or a paired alias.
    MachineMetaSet {
        target: crate::machines::meta::MetaTarget,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::machines::meta::de_patch"
        )]
        role_note: Option<Option<String>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::machines::meta::de_patch"
        )]
        max_workers: Option<Option<u32>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::machines::meta::de_patch"
        )]
        display_name: Option<Option<String>>,
    },
    /// Made by this core only (`remote_authorize`): the owner's start on another machine with that machine's access,
    /// which the other Mac's core enforces. An older core fails to read it, so a start never goes there uncapped.
    MachineStart {
        access: crate::machines::MachineAccess,
        start: Box<Request>,
    },
    /// SET-2: owner-only remote settings read/write wrapper (fail-closed on older cores).
    MachineSettings {
        #[serde(default)]
        machine: String,
        inner: Box<Request>,
    },
    /// The skills that Builder, Reviewer and Scout carry, as the window of the user's other Mac shows them. It goes only
    /// inside `machine_settings`, over the relay.
    RoleSkillsSeen,
    /// SET-2: destination admission wrapper carrying the origin worker cap. Older cores fail closed on unknown variant.
    Admit {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cap: Option<u32>,
        start: Box<Request>,
    },
    MachineDetails {
        alias: Option<String>,
    },
    MachineAliases,
    MachineProbe {
        host: String,
        user: Option<String>,
        port: Option<u32>,
    },
    MachineShare,
    MachineTrust {
        alias: String,
        link: String,
    },
    MachineStatus {
        label: Option<String>,
        #[serde(default)]
        retry: bool,
    },
    /// Read-only machine health snapshot (`v: 1`), allowed on every link level.
    Health,
    /// Read-only list of directed machine links from this core, allowed on every link level.
    Links,
    /// Machine policy, link lifecycle, folder mapping, and session proposal operations.
    MachinePolicy {
        action: crate::machines::policy::Action,
    },
    /// Read-only placement dry run (`nunchiro place explain`, MCP `place_explain`). Starts nothing.
    PlaceExplain {
        project: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        needs: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<crate::machines::place::PermissionMode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<AgentKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        continues: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        class: Option<crate::machines::place::SeatClass>,
    },
    /// Opt-in placement wrapper for a start carrying `--machine <m|auto|local>` and `--needs`.
    /// Unwrapped on the Home core; never sent over SSH to a peer.
    PlaceStart {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        needs: Vec<String>,
        start: Box<Request>,
    },
    /// Read-only bounded folder discovery on the destination core by normalized origin URL.
    FolderProbe {
        repos: Vec<String>,
        #[serde(default)]
        hints: Vec<String>,
    },
    Forwarded {
        caller: crate::machines::Caller,
        request: Box<Request>,
    },
    /// The daily copy of the task database of another Mac, whose machine id is `source`. Made by that Mac's core only and
    /// taken only from its relay; no envelope carries it.
    StoreCopyPut {
        source: String,
        step: crate::database::receive::CopyStep,
    },
}

const OWNER_LOCAL_LOCKED: AccessRow = HUMAN_ONLY;

const OWNER_LOCAL_OFFLOCK: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const OWNER_LOCAL_WINDOW_OFFLOCK: AccessRow = AccessRow {
    owner: OwnerAccess::WindowOnly,
    ..OWNER_LOCAL_OFFLOCK
};

const OWNER_LOCAL_OFFLOCK_QUIET: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    holds_active: false,
    ..HUMAN_ONLY
};

const OWNER_LOCAL_PRELOCK: AccessRow = AccessRow {
    lock_kind: LockKind::PreLock,
    ..HUMAN_ONLY
};

const OWNER_FWD_PRELOCK_QUIET: AccessRow = AccessRow {
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::PreLock,
    holds_active: false,
    ..HUMAN_ONLY
};

const RELAY_SERVICE: AccessRow = AccessRow {
    owner: OwnerAccess::RelayOnly,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::RelayOnly,
    lock_kind: LockKind::PreLock,
    ..HUMAN_ONLY
};

const ENV_REMOTE: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Envelope,
    lock_kind: LockKind::PreLock,
    nested_check: NestedCheck::RemoteInner,
    holds_active: false,
    ..HUMAN_ONLY
};

const ENV_MACHINE_START: AccessRow = AccessRow {
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Envelope,
    lock_kind: LockKind::PreLock,
    nested_check: NestedCheck::MachineStartInner,
    ..HUMAN_ONLY
};

const ENV_MACHINE_SETTINGS: AccessRow = AccessRow {
    route: RouteKind::Envelope,
    lock_kind: LockKind::PreLock,
    nested_check: NestedCheck::MachineSettingsInner,
    ..HUMAN_ONLY
};

const ENV_ADMIT: AccessRow = AccessRow {
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Envelope,
    lock_kind: LockKind::PreLock,
    nested_check: NestedCheck::AdmitStart,
    ..HUMAN_ONLY
};

const ENV_PLACE_START: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    route: RouteKind::Envelope,
    lock_kind: LockKind::OffLock,
    nested_check: NestedCheck::PlaceStartInner,
    ..HUMAN_ONLY
};

const PRELOCK_MACHINE_LIST: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    token_session: TokenAccess::Full,
    lock_kind: LockKind::PreLock,
    response_filter: ResponseFilter::CallerProject,
    holds_active: false,
    ..HUMAN_ONLY
};

const PRELOCK_RO_FULL: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    token_session: TokenAccess::Full,
    peer_machine: PeerAccess::ReadOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::PreLock,
    ..HUMAN_ONLY
};

const PRELOCK_LINKS: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    peer_machine: PeerAccess::ReadOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::PreLock,
    ..HUMAN_ONLY
};

const PRELOCK_PLACE_EXPLAIN: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    lock_kind: LockKind::PreLock,
    ..HUMAN_ONLY
};

const POLICY_PROPOSE: AccessRow = AccessRow {
    owner: OwnerAccess::SessionOnly,
    agent_session: AgentAccess::AllowWithCheck,
    lock_kind: LockKind::PreLock,
    ..HUMAN_ONLY
};

fn row_forwarded(inner: &Request) -> AccessRow {
    let peer_machine = crate::access::access_row(inner).peer_machine;
    AccessRow {
        peer_machine,
        route: RouteKind::Envelope,
        lock_kind: LockKind::PreLock,
        nested_check: NestedCheck::ForwardedInner,
        ..HUMAN_ONLY
    }
}

fn row_machine_policy(action: &crate::machines::policy::Action) -> AccessRow {
    use crate::machines::policy::Action;
    match action {
        Action::Propose { .. } => POLICY_PROPOSE,
        Action::Set { .. }
        | Action::When { .. }
        | Action::Link { .. }
        | Action::Unlink { .. }
        | Action::FolderSet { .. } => OWNER_LOCAL_PRELOCK,
    }
}

impl MachineReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::RemoteService { .. } => "remote_service",
            Self::Remote { .. } => "remote",
            Self::AddMachine { .. } => "add_machine",
            Self::ForgetMachine { .. } => "forget_machine",
            Self::MachineSet { .. } => "machine_set",
            Self::MachineList => "machine_list",
            Self::MachineMetaSet { .. } => "machine_meta_set",
            Self::MachineStart { .. } => "machine_start",
            Self::MachineSettings { .. } => "machine_settings",
            Self::RoleSkillsSeen => "role_skills_seen",
            Self::Admit { .. } => "admit",
            Self::MachineDetails { .. } => "machine_details",
            Self::MachineAliases => "machine_aliases",
            Self::MachineProbe { .. } => "machine_probe",
            Self::MachineShare => "machine_share",
            Self::MachineTrust { .. } => "machine_trust",
            Self::MachineStatus { .. } => "machine_status",
            Self::Health => "health",
            Self::Links => "links",
            Self::MachinePolicy { .. } => "machine_policy",
            Self::PlaceExplain { .. } => "place_explain",
            Self::PlaceStart { .. } => "place_start",
            Self::FolderProbe { .. } => "folder_probe",
            Self::Forwarded { .. } => "forwarded",
            Self::StoreCopyPut { .. } => "store_copy_put",
        }
    }

    /// Exhaustive canonical PascalCase variant name.
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::RemoteService { .. } => "RemoteService",
            Self::Remote { .. } => "Remote",
            Self::AddMachine { .. } => "AddMachine",
            Self::ForgetMachine { .. } => "ForgetMachine",
            Self::MachineSet { .. } => "MachineSet",
            Self::MachineList => "MachineList",
            Self::MachineMetaSet { .. } => "MachineMetaSet",
            Self::MachineStart { .. } => "MachineStart",
            Self::MachineSettings { .. } => "MachineSettings",
            Self::RoleSkillsSeen => "RoleSkillsSeen",
            Self::Admit { .. } => "Admit",
            Self::MachineDetails { .. } => "MachineDetails",
            Self::MachineAliases => "MachineAliases",
            Self::MachineProbe { .. } => "MachineProbe",
            Self::MachineShare => "MachineShare",
            Self::MachineTrust { .. } => "MachineTrust",
            Self::MachineStatus { .. } => "MachineStatus",
            Self::Health => "Health",
            Self::Links => "Links",
            Self::MachinePolicy { .. } => "MachinePolicy",
            Self::PlaceExplain { .. } => "PlaceExplain",
            Self::PlaceStart { .. } => "PlaceStart",
            Self::FolderProbe { .. } => "FolderProbe",
            Self::Forwarded { .. } => "Forwarded",
            Self::StoreCopyPut { .. } => "StoreCopyPut",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    pub fn access(&self) -> AccessRow {
        match self {
            Self::RemoteService { .. } | Self::StoreCopyPut { .. } => RELAY_SERVICE,
            Self::Remote { .. } => ENV_REMOTE,
            Self::AddMachine { .. } | Self::MachineSet { .. } | Self::MachineMetaSet { .. } => {
                OWNER_LOCAL_LOCKED
            }
            Self::ForgetMachine { .. }
            | Self::MachineAliases
            | Self::MachineProbe { .. }
            | Self::MachineShare
            | Self::MachineTrust { .. } => OWNER_LOCAL_OFFLOCK,
            Self::MachineDetails { .. } => OWNER_LOCAL_OFFLOCK_QUIET,
            Self::MachineList => PRELOCK_MACHINE_LIST,
            Self::MachineStart { .. } => ENV_MACHINE_START,
            Self::MachineSettings { .. } => ENV_MACHINE_SETTINGS,
            Self::RoleSkillsSeen => OWNER_LOCAL_WINDOW_OFFLOCK,
            Self::Admit { .. } => ENV_ADMIT,
            Self::MachineStatus { .. } => OWNER_FWD_PRELOCK_QUIET,
            Self::Health | Self::FolderProbe { .. } => PRELOCK_RO_FULL,
            Self::Links => PRELOCK_LINKS,
            Self::MachinePolicy { action } => row_machine_policy(action),
            Self::PlaceExplain { .. } => PRELOCK_PLACE_EXPLAIN,
            Self::PlaceStart { .. } => ENV_PLACE_START,
            Self::Forwarded { request, .. } => row_forwarded(request),
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for MachineReq {
    fn access(&self) -> AccessRow {
        MachineReq::access(self)
    }
}

fn de_machine_envelopes<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
    depth: usize,
) -> Result<Option<MachineReq>, E> {
    use super::legacy_codec::take_request;
    Ok(Some(match op {
        "remote_service" => MachineReq::RemoteService {
            restart: take_typed(fields, "restart")?,
        },
        "remote" => MachineReq::Remote {
            machine: take_typed(fields, "machine")?,
            user: take_opt(fields, "user")?,
            request: take_request(fields, "request", depth + 1)?,
        },
        "machine_start" => MachineReq::MachineStart {
            access: take_typed(fields, "access")?,
            start: take_request(fields, "start", depth + 1)?,
        },
        "machine_settings" => MachineReq::MachineSettings {
            machine: take_default(fields, "machine")?,
            inner: take_request(fields, "inner", depth + 1)?,
        },
        "admit" => MachineReq::Admit {
            cap: take_opt(fields, "cap")?,
            start: take_request(fields, "start", depth + 1)?,
        },
        "place_start" => MachineReq::PlaceStart {
            machine: take_opt(fields, "machine")?,
            needs: take_default(fields, "needs")?,
            start: take_request(fields, "start", depth + 1)?,
        },
        "store_copy_put" => MachineReq::StoreCopyPut {
            source: take_typed(fields, "source")?,
            step: take_typed(fields, "step")?,
        },
        "forwarded" => MachineReq::Forwarded {
            caller: take_typed(fields, "caller")?,
            request: take_request(fields, "request", depth + 1)?,
        },
        _ => return Ok(None),
    }))
}

fn de_machine_ops<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<MachineReq, E> {
    match op {
        "add_machine" => Ok(MachineReq::AddMachine {
            alias: take_typed(fields, "alias")?,
            host: take_typed(fields, "host")?,
            user: take_opt(fields, "user")?,
            port: take_opt(fields, "port")?,
            replace: take_default(fields, "replace")?,
        }),
        "forget_machine" => Ok(MachineReq::ForgetMachine {
            alias: take_typed(fields, "alias")?,
        }),
        "machine_set" => Ok(MachineReq::MachineSet {
            alias: take_typed(fields, "alias")?,
            access: take_opt(fields, "access")?,
            projects: take_opt(fields, "projects")?,
        }),
        "machine_list" => Ok(MachineReq::MachineList),
        "machine_meta_set" => Ok(MachineReq::MachineMetaSet {
            target: take_typed(fields, "target")?,
            role_note: take_patch(fields, "role_note")?,
            max_workers: take_patch(fields, "max_workers")?,
            display_name: take_patch(fields, "display_name")?,
        }),
        "machine_details" => Ok(MachineReq::MachineDetails {
            alias: take_opt(fields, "alias")?,
        }),
        "machine_aliases" => Ok(MachineReq::MachineAliases),
        "machine_probe" => Ok(MachineReq::MachineProbe {
            host: take_typed(fields, "host")?,
            user: take_opt(fields, "user")?,
            port: take_opt(fields, "port")?,
        }),
        "machine_share" => Ok(MachineReq::MachineShare),
        // An older app must not ignore a field that a later one adds to this read.
        "role_skills_seen" => match fields.keys().next() {
            Some(extra) => Err(de::Error::unknown_field(extra, &["op"])),
            None => Ok(MachineReq::RoleSkillsSeen),
        },
        "machine_trust" => Ok(MachineReq::MachineTrust {
            alias: take_typed(fields, "alias")?,
            link: take_typed(fields, "link")?,
        }),
        "machine_status" => Ok(MachineReq::MachineStatus {
            label: take_opt(fields, "label")?,
            retry: take_default(fields, "retry")?,
        }),
        "health" => Ok(MachineReq::Health),
        "links" => Ok(MachineReq::Links),
        "machine_policy" => Ok(MachineReq::MachinePolicy {
            action: take_typed(fields, "action")?,
        }),
        "place_explain" => Ok(MachineReq::PlaceExplain {
            project: take_typed(fields, "project")?,
            machine: take_opt(fields, "machine")?,
            needs: take_default(fields, "needs")?,
            mode: take_opt(fields, "mode")?,
            kind: take_opt(fields, "kind")?,
            continues: take_opt(fields, "continues")?,
            class: take_opt(fields, "class")?,
        }),
        "folder_probe" => Ok(MachineReq::FolderProbe {
            repos: take_typed(fields, "repos")?,
            hints: take_default(fields, "hints")?,
        }),
        other => Err(de::Error::unknown_variant(other, MACHINE_ALL_OPS)),
    }
}

impl MachineReq {
    /// Decode a `MachineReq` directly from an already-validated `(op, fields)` map.
    pub fn from_fields<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
    ) -> Result<Self, E> {
        Self::from_fields_at_depth(op, fields, 0)
    }

    pub(super) fn from_fields_at_depth<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
        depth: usize,
    ) -> Result<Self, E> {
        if let Some(req) = de_machine_envelopes(op, fields, depth)? {
            return Ok(req);
        }
        de_machine_ops(op, fields)
    }
}

impl<'de> Deserialize<'de> for MachineReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MachineReqVisitor;

        impl<'de> Visitor<'de> for MachineReqVisitor {
            type Value = MachineReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a machine request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                MachineReq::from_fields_at_depth(&op, &mut fields, 0)
            }
        }

        deserializer.deserialize_map(MachineReqVisitor)
    }
}
