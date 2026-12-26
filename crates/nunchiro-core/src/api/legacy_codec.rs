//! Flat-wire `Serialize` and `Deserialize` codec for `api::Request`.
//!
//! Dispatches the 10 migrated domain sub-enums directly to their field decoders (single
//! `read_unique_map` pass, bounded `Box<Request>` nesting depth) and delegates the remaining
//! legacy variants directly to `#[serde(remote = "Self")]` on `Request` with zero duplicate
//! DTOs and zero conversion shims (ADR 0004 §1).
use super::{
    APPROVAL_ALL_OPS, ApprovalReq, BOARD_ALL_OPS, BoardReq, CHAT_ALL_OPS, ChatReq, MACHINE_ALL_OPS,
    MachineReq, PERMISSION_ALL_OPS, PermissionReq, Request, SCHEDULE_ALL_OPS, SESSION_ALL_OPS,
    ScheduleReq, SessionReq, TOKEN_ALL_OPS, TREE_ALL_OPS, TokenReq, TreeReq, WIDGET_ALL_OPS,
    WidgetReq,
};
use nunchiro_wire::flat::read_unique_map;
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map as JsonMap, Value};
use std::fmt;

/// Maximum recursive `Box<Request>` envelope nesting depth allowed on the wire.
/// Legitimate multi-layer envelopes (`Remote` -> `Admit` -> `MachineStart` -> `StartAnyway` -> `Start`)
/// use `<= 5` levels; deeper frames fail fast before consuming worker thread stack.
pub const MAX_REQUEST_NESTING: usize = 8;

/// Complete canonical list of all `Request` flat-wire `op` discriminators in declaration order.
pub const ALL_OPS: &[&str] = &[
    "remote_service",
    "remote",
    "add_machine",
    "forget_machine",
    "machine_set",
    "machine_list",
    "machine_meta_set",
    "machine_start",
    "machine_settings",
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
    "chat_page",
    "handoff_preview",
    "handoff_send",
    "pr_chip",
    "subagents",
    "pr_live",
    "pr_live_set",
    "pr_watch",
    "pr_front",
    "pr_view",
    "pr_list",
    "pr_merge",
    "pr_branch",
    "git_push",
    "pr_draft",
    "pr_write",
    "pr_write_cancel",
    "commit_draft",
    "git_commit",
    "pr_create",
    "libs_resolve",
    "libs_entry",
    "token_create",
    "token_list",
    "token_revoke",
    "account_list",
    "account_check",
    "account_add",
    "account_rename",
    "account_usage",
    "codex_reset_read",
    "codex_reset_use",
    "codex_reset_log",
    "usage_detail",
    "session_context",
    "user_commands",
    "account_remove",
    "account_sign_in",
    "account_sign_in_code",
    "account_sign_in_cancel",
    "account_sign_in_state",
    "agent_update_start",
    "agent_update_cancel",
    "agent_update_state",
    "agent_models",
    "first_run",
    "problem_fix",
    "worktree",
    "agent_send",
    "agent_prompt",
    "folder_offer",
    "folder_remove",
    "steer_now",
    "agent_keys",
    "agent_read",
    "agent_get",
    "agent_failover",
    "events",
    "cancel_send",
    "board_snapshot",
    "board_brief",
    "board_pin",
    "board_seen",
    "board_put",
    "board_delete",
    "board_move",
    "board_resolve",
    "board_columns_put",
    "board_settings_put",
    "board_task_put",
    "board_undo",
    "board_done",
    "board_add",
    "board_self",
    "tree_get",
    "tree_edit",
    "start",
    "start_anyway",
    "start_or_wait",
    "memory_wait_list",
    "memory_wait_go",
    "memory_wait_cancel",
    "mac_run_now",
    "list",
    "snapshot",
    "read",
    "send_text",
    "send_keys",
    "resize",
    "close",
    "close_idle",
    "session_tidy",
    "close_undo",
    "label",
    "hook",
    "library",
    "config_propose",
    "queue_connect",
    "answer",
    "window_answer",
    "stop",
    "exit",
    "exit_if_idle",
    "exit_blockers",
    "window_auth",
    "board_source_status",
    "board_source_grant",
    "files_list",
    "file_read",
    "file_write",
    "files_search",
    "acp_agent_status",
    "acp_agent_grant",
    "acp_agents",
    "acp_agent_check",
    "acp_agent_add",
    "acp_agent_login",
    "acp_agent_sign_in",
    "acp_agent_sign_in_state",
    "acp_agent_sign_in_cancel",
    "acp_agent_sign_out",
    "acp_agent_try",
    "extensions_list",
    "extensions_mcp_add",
    "extensions_mcp_remove",
    "extensions_item_files",
    "extensions_item_read",
    "extensions_item_save",
    "extensions_skill_new",
    "extensions_item_remove",
    "approval_status",
    "approval_grant",
    "setup_status",
    "setup_grant",
    "diff_list",
    "diff_file",
    "quit_settings",
    "git_providers",
    "permission_answers",
    "layout",
    "widget_list",
    "widget_run",
    "widget_act",
    "widget_page",
    "widget_page_data",
    "plugin",
    "trigger",
    "switch_model",
    "set_mode",
    "agent_permission_get",
    "agent_permission_set",
    "agent_command_status",
    "agent_command_check",
    "agent_command_grant",
    "agent_command_reset",
    "image_put",
    "project_create",
    "project_clone",
    "project_clone_state",
    "project_clone_cancel",
    "open_in_editor",
    "editor_apps",
    "project_icon_set",
    "project_icon_get",
    "project_folders",
    "project_locate",
    "schedule_list",
    "schedule_add",
    "schedule_remove",
    "schedule_run_now",
    "schedule_pause",
    "schedule_precheck",
    "routine",
    "schedule_propose",
    "trigger_propose",
    "skill_propose",
    "skill_undo",
    "receipt_undo",
    "bot_offer",
    "bot_face_set",
    "bot_face_clear",
    "bot_face_upload",
    "bot_face_get",
    "bot_face_propose",
    "bot_templates",
    "bot_template_install",
    "bot_export",
    "bot_memory",
    "schedule_change",
    "outbox_stage",
    "outbox_spend",
    "agent_list",
    "limit_resume",
    "typing",
    "send_now",
    "send_later",
    "send_attach",
    "send_detach",
    "draft_taken",
    "draft_put_back",
    "take_back",
    "direct",
    "team_open",
    "task",
    "role",
    "role_skills_seen",
    "note",
    "room_send",
    "room_reply",
    "room_check",
    "room_thread",
    "room_read",
    "room_pin",
    "room_answer",
];

/// Flat-wire `op` discriminators for the remaining legacy `Request` variants.
pub(crate) const LEGACY_ALL_OPS: &[&str] = &[
    "pr_chip",
    "pr_live",
    "pr_live_set",
    "pr_watch",
    "pr_front",
    "pr_view",
    "pr_list",
    "pr_merge",
    "pr_branch",
    "git_push",
    "pr_draft",
    "pr_write",
    "pr_write_cancel",
    "commit_draft",
    "git_commit",
    "pr_create",
    "libs_resolve",
    "libs_entry",
    "account_list",
    "account_check",
    "account_add",
    "account_rename",
    "account_usage",
    "codex_reset_read",
    "codex_reset_use",
    "codex_reset_log",
    "usage_detail",
    "user_commands",
    "account_remove",
    "account_sign_in",
    "account_sign_in_code",
    "account_sign_in_cancel",
    "account_sign_in_state",
    "agent_update_start",
    "agent_update_cancel",
    "agent_update_state",
    "agent_models",
    "first_run",
    "problem_fix",
    "worktree",
    "stop",
    "exit",
    "exit_if_idle",
    "exit_blockers",
    "window_auth",
    "files_list",
    "file_read",
    "file_write",
    "files_search",
    "acp_agent_status",
    "acp_agent_grant",
    "acp_agents",
    "acp_agent_check",
    "acp_agent_add",
    "acp_agent_login",
    "acp_agent_sign_in",
    "acp_agent_sign_in_state",
    "acp_agent_sign_in_cancel",
    "acp_agent_sign_out",
    "acp_agent_try",
    "extensions_list",
    "extensions_mcp_add",
    "extensions_mcp_remove",
    "extensions_item_files",
    "extensions_item_read",
    "extensions_item_save",
    "extensions_skill_new",
    "extensions_item_remove",
    "quit_settings",
    "git_providers",
    "layout",
    "plugin",
    "trigger",
    "project_create",
    "project_clone",
    "project_clone_state",
    "project_clone_cancel",
    "open_in_editor",
    "editor_apps",
    "project_icon_set",
    "project_icon_get",
    "project_folders",
    "project_locate",
    "routine",
    "trigger_propose",
    "skill_propose",
    "skill_undo",
    "receipt_undo",
    "bot_offer",
    "bot_face_set",
    "bot_face_clear",
    "bot_face_upload",
    "bot_face_get",
    "bot_face_propose",
    "bot_templates",
    "bot_template_install",
    "bot_export",
    "bot_memory",
    "team_open",
    "task",
    "role",
    "role_skills_seen",
    "note",
    "room_send",
    "room_reply",
    "room_check",
    "room_thread",
    "room_read",
    "room_pin",
    "room_answer",
];

impl From<MachineReq> for Request {
    fn from(req: MachineReq) -> Self {
        Self::Machine(req)
    }
}

impl From<TokenReq> for Request {
    fn from(req: TokenReq) -> Self {
        Self::Token(req)
    }
}

impl From<PermissionReq> for Request {
    fn from(req: PermissionReq) -> Self {
        Self::Permission(req)
    }
}

impl From<ApprovalReq> for Request {
    fn from(req: ApprovalReq) -> Self {
        Self::Approval(req)
    }
}

impl From<SessionReq> for Request {
    fn from(req: SessionReq) -> Self {
        Self::Session(req)
    }
}

impl From<ChatReq> for Request {
    fn from(req: ChatReq) -> Self {
        Self::Chat(req)
    }
}

impl From<BoardReq> for Request {
    fn from(req: BoardReq) -> Self {
        Self::Board(req)
    }
}

impl From<TreeReq> for Request {
    fn from(req: TreeReq) -> Self {
        Self::Tree(req)
    }
}

impl From<ScheduleReq> for Request {
    fn from(req: ScheduleReq) -> Self {
        Self::Schedule(req)
    }
}

impl From<WidgetReq> for Request {
    fn from(req: WidgetReq) -> Self {
        Self::Widget(req)
    }
}

impl Serialize for Request {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Machine(req) => req.serialize(serializer),
            Self::Token(req) => req.serialize(serializer),
            Self::Permission(req) => req.serialize(serializer),
            Self::Approval(req) => req.serialize(serializer),
            Self::Session(req) => req.serialize(serializer),
            Self::Chat(req) => req.serialize(serializer),
            Self::Board(req) => req.serialize(serializer),
            Self::Tree(req) => req.serialize(serializer),
            Self::Schedule(req) => req.serialize(serializer),
            Self::Widget(req) => req.serialize(serializer),
            other => Request::serialize(other, serializer),
        }
    }
}

/// Decode a nested `Box<Request>` field from an already-unique JSON map without re-walking its
/// subtree, enforcing [`MAX_REQUEST_NESTING`].
pub(super) fn take_request<E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
    depth: usize,
) -> Result<Box<Request>, E> {
    let val = fields
        .remove(key)
        .ok_or_else(|| de::Error::missing_field(key))?;
    decode_request_value(val, depth).map(Box::new)
}

fn decode_request_value<E: de::Error>(val: Value, depth: usize) -> Result<Request, E> {
    if depth > MAX_REQUEST_NESTING {
        return Err(de::Error::custom(format!(
            "request nesting depth exceeds limit of {MAX_REQUEST_NESTING}"
        )));
    }
    let mut fields = match val {
        Value::Object(map) => map,
        _ => {
            return Err(de::Error::custom(
                "expected a request JSON object with an `op` tag",
            ));
        }
    };
    let op = match fields.remove("op") {
        Some(Value::String(op)) => op,
        Some(_) => {
            return Err(de::Error::custom(
                "invalid type for field `op`: expected string",
            ));
        }
        None => return Err(de::Error::missing_field("op")),
    };
    decode_request_fields(op, fields, depth)
}

fn decode_request_fields<E: de::Error>(
    op: String,
    mut fields: JsonMap<String, Value>,
    depth: usize,
) -> Result<Request, E> {
    if depth > MAX_REQUEST_NESTING {
        return Err(de::Error::custom(format!(
            "request nesting depth exceeds limit of {MAX_REQUEST_NESTING}"
        )));
    }
    let op_str = op.as_str();
    if MACHINE_ALL_OPS.contains(&op_str) {
        MachineReq::from_fields_at_depth(op_str, &mut fields, depth).map(Request::Machine)
    } else if TOKEN_ALL_OPS.contains(&op_str) {
        TokenReq::from_fields(op_str, &mut fields).map(Request::Token)
    } else if PERMISSION_ALL_OPS.contains(&op_str) {
        PermissionReq::from_fields(op_str, &mut fields).map(Request::Permission)
    } else if APPROVAL_ALL_OPS.contains(&op_str) {
        ApprovalReq::from_fields(op_str, &mut fields).map(Request::Approval)
    } else if SESSION_ALL_OPS.contains(&op_str) {
        SessionReq::from_fields_at_depth(op_str, &mut fields, depth).map(Request::Session)
    } else if CHAT_ALL_OPS.contains(&op_str) {
        ChatReq::from_fields(op_str, &mut fields).map(Request::Chat)
    } else if BOARD_ALL_OPS.contains(&op_str) {
        BoardReq::from_fields(op_str, &mut fields).map(Request::Board)
    } else if TREE_ALL_OPS.contains(&op_str) {
        TreeReq::from_fields(op_str, &mut fields).map(Request::Tree)
    } else if SCHEDULE_ALL_OPS.contains(&op_str) {
        ScheduleReq::from_fields(op_str, &mut fields).map(Request::Schedule)
    } else if WIDGET_ALL_OPS.contains(&op_str) {
        WidgetReq::from_fields(op_str, &mut fields).map(Request::Widget)
    } else if LEGACY_ALL_OPS.contains(&op_str) {
        // An older app must not ignore a field that a later one adds to this read.
        if op_str == "role_skills_seen"
            && let Some(extra) = fields.keys().next()
        {
            return Err(de::Error::unknown_field(extra, &["op"]));
        }
        fields.insert("op".into(), Value::String(op));
        Request::deserialize(Value::Object(fields)).map_err(de::Error::custom)
    } else {
        Err(de::Error::unknown_variant(op_str, ALL_OPS))
    }
}

impl<'de> Deserialize<'de> for Request {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RequestVisitor;

        impl<'de> Visitor<'de> for RequestVisitor {
            type Value = Request;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, fields) = read_unique_map(map, "op")?;
                decode_request_fields(op, fields, 0)
            }
        }

        deserializer.deserialize_map(RequestVisitor)
    }
}
