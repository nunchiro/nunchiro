//! Flat-wire `Serialize` and `Deserialize` codec for `api::Request`.
//!
//! Preserves 100% wire compatibility across the 6 migrated domain sub-enums and the
//! remaining legacy variants, including exact `serde::de::Error::unknown_variant(op, ALL_OPS)`
//! wording and duplicate-tag rejection.
use super::legacy_wire::{ALL_OPS, LEGACY_ALL_OPS, LegacyWire};
use super::{
    APPROVAL_ALL_OPS, ApprovalReq, CHAT_ALL_OPS, ChatReq, MACHINE_ALL_OPS, MachineReq,
    PERMISSION_ALL_OPS, PermissionReq, Request, SESSION_ALL_OPS, SessionReq, TOKEN_ALL_OPS,
    TokenReq,
};
use nunchiro_wire::flat::read_unique_map;
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::fmt;
use std::ops::ControlFlow;

fn to_legacy_part_0(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::PrChip { id } => ControlFlow::Break(LegacyWire::PrChip { id }),
        Request::PrLive { url } => ControlFlow::Break(LegacyWire::PrLive { url }),
        Request::PrLiveSet { on, offered } => {
            ControlFlow::Break(LegacyWire::PrLiveSet { on, offered })
        }
        Request::PrWatch { url, on } => ControlFlow::Break(LegacyWire::PrWatch { url, on }),
        Request::PrFront { front } => ControlFlow::Break(LegacyWire::PrFront { front }),
        Request::PrView { url } => ControlFlow::Break(LegacyWire::PrView { url }),
        Request::PrList { issues } => ControlFlow::Break(LegacyWire::PrList { issues }),
        Request::PrMerge { url, method, head } => {
            ControlFlow::Break(LegacyWire::PrMerge { url, method, head })
        }
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_1(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::PrBranch { path } => ControlFlow::Break(LegacyWire::PrBranch { path }),
        Request::GitPush { session, shown } => {
            ControlFlow::Break(LegacyWire::GitPush { session, shown })
        }
        Request::PrDraft { session } => ControlFlow::Break(LegacyWire::PrDraft { session }),
        Request::PrWrite { session, commit } => {
            ControlFlow::Break(LegacyWire::PrWrite { session, commit })
        }
        Request::PrWriteCancel { session } => {
            ControlFlow::Break(LegacyWire::PrWriteCancel { session })
        }
        Request::CommitDraft { session } => ControlFlow::Break(LegacyWire::CommitDraft { session }),
        Request::GitCommit {
            session,
            message,
            head,
            changes,
        } => ControlFlow::Break(LegacyWire::GitCommit {
            session,
            message,
            head,
            changes,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_2(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::PrCreate {
            session,
            shown,
            title,
            body,
            base,
            draft,
        } => ControlFlow::Break(LegacyWire::PrCreate {
            session,
            shown,
            title,
            body,
            base,
            draft,
        }),
        Request::LibsResolve { urls, requester } => {
            ControlFlow::Break(LegacyWire::LibsResolve { urls, requester })
        }
        Request::LibsEntry { sha384 } => ControlFlow::Break(LegacyWire::LibsEntry { sha384 }),
        Request::AccountList => ControlFlow::Break(LegacyWire::AccountList),
        Request::AccountCheck { agent, force } => {
            ControlFlow::Break(LegacyWire::AccountCheck { agent, force })
        }
        Request::AccountAdd { agent, label } => {
            ControlFlow::Break(LegacyWire::AccountAdd { agent, label })
        }
        Request::AccountRename { agent, id, label } => {
            ControlFlow::Break(LegacyWire::AccountRename { agent, id, label })
        }
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_3(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::AccountUsage { limits, refresh } => {
            ControlFlow::Break(LegacyWire::AccountUsage { limits, refresh })
        }
        Request::CodexResetRead { account } => {
            ControlFlow::Break(LegacyWire::CodexResetRead { account })
        }
        Request::CodexResetUse { account, reason } => {
            ControlFlow::Break(LegacyWire::CodexResetUse { account, reason })
        }
        Request::CodexResetLog => ControlFlow::Break(LegacyWire::CodexResetLog),
        Request::UsageDetail {
            days,
            account,
            sessions,
        } => ControlFlow::Break(LegacyWire::UsageDetail {
            days,
            account,
            sessions,
        }),
        Request::UserCommands { kind } => ControlFlow::Break(LegacyWire::UserCommands { kind }),
        Request::AccountRemove {
            agent,
            id,
            step,
            leftovers,
        } => ControlFlow::Break(LegacyWire::AccountRemove {
            agent,
            id,
            step,
            leftovers,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_4(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::AccountSignIn { agent, label, id } => {
            ControlFlow::Break(LegacyWire::AccountSignIn { agent, label, id })
        }
        Request::AccountSignInCode { attempt, code } => {
            ControlFlow::Break(LegacyWire::AccountSignInCode { attempt, code })
        }
        Request::AccountSignInCancel { attempt } => {
            ControlFlow::Break(LegacyWire::AccountSignInCancel { attempt })
        }
        Request::AccountSignInState { attempt } => {
            ControlFlow::Break(LegacyWire::AccountSignInState { attempt })
        }
        Request::AgentUpdateStart { tool } => {
            ControlFlow::Break(LegacyWire::AgentUpdateStart { tool })
        }
        Request::AgentUpdateCancel { tool } => {
            ControlFlow::Break(LegacyWire::AgentUpdateCancel { tool })
        }
        Request::AgentUpdateState => ControlFlow::Break(LegacyWire::AgentUpdateState),
        Request::AgentModels => ControlFlow::Break(LegacyWire::AgentModels),
        Request::FirstRun => ControlFlow::Break(LegacyWire::FirstRun),
        Request::ProblemFix { id, fix } => ControlFlow::Break(LegacyWire::ProblemFix { id, fix }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_5(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::Worktree {
            operation,
            project,
            path,
            branch,
            base,
            label,
            from,
            confirm,
        } => ControlFlow::Break(LegacyWire::Worktree {
            operation,
            project,
            path,
            branch,
            base,
            label,
            from,
            confirm,
        }),
        Request::BoardSnapshot => ControlFlow::Break(LegacyWire::BoardSnapshot),
        Request::BoardSeen { id, completion_seq } => {
            ControlFlow::Break(LegacyWire::BoardSeen { id, completion_seq })
        }
        Request::BoardPut {
            id,
            title,
            note,
            session_id,
            column,
        } => ControlFlow::Break(LegacyWire::BoardPut {
            id,
            title,
            note,
            session_id,
            column,
        }),
        Request::BoardDelete { id } => ControlFlow::Break(LegacyWire::BoardDelete { id }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_6(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::BoardMove { source, id, column } => {
            ControlFlow::Break(LegacyWire::BoardMove { source, id, column })
        }
        Request::BoardResolve {
            identity,
            updated_at,
        } => ControlFlow::Break(LegacyWire::BoardResolve {
            identity,
            updated_at,
        }),
        Request::BoardColumnsPut { revision, columns } => {
            ControlFlow::Break(LegacyWire::BoardColumnsPut { revision, columns })
        }
        Request::BoardSettingsPut {
            revision,
            stale_minutes,
            turn_end_nudge,
            done_days,
        } => ControlFlow::Break(LegacyWire::BoardSettingsPut {
            revision,
            stale_minutes,
            turn_end_nudge,
            done_days,
        }),
        Request::BoardTaskPut {
            id,
            group,
            reference,
            receipt,
            waits_on,
            attachments,
        } => ControlFlow::Break(LegacyWire::BoardTaskPut {
            id,
            group,
            reference,
            receipt,
            waits_on,
            attachments,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_7(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::BoardUndo { id } => ControlFlow::Break(LegacyWire::BoardUndo { id }),
        Request::BoardDone { id, receipt } => {
            ControlFlow::Break(LegacyWire::BoardDone { id, receipt })
        }
        Request::BoardAdd {
            title,
            group,
            reference,
            waits_on,
            attachments,
        } => ControlFlow::Break(LegacyWire::BoardAdd {
            title,
            group,
            reference,
            waits_on,
            attachments,
        }),
        Request::BoardSelf => ControlFlow::Break(LegacyWire::BoardSelf),
        Request::TreeGet => ControlFlow::Break(LegacyWire::TreeGet),
        Request::TreeEdit { edit } => ControlFlow::Break(LegacyWire::TreeEdit { edit }),
        Request::Stop => ControlFlow::Break(LegacyWire::Stop),
        Request::Exit => ControlFlow::Break(LegacyWire::Exit),
        Request::ExitIfIdle { holder_floor } => {
            ControlFlow::Break(LegacyWire::ExitIfIdle { holder_floor })
        }
        Request::ExitBlockers { holder_floor } => {
            ControlFlow::Break(LegacyWire::ExitBlockers { holder_floor })
        }
        Request::WindowAuth => ControlFlow::Break(LegacyWire::WindowAuth),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_8(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::BoardSourceStatus { name } => {
            ControlFlow::Break(LegacyWire::BoardSourceStatus { name })
        }
        Request::BoardSourceGrant { name, level, hash } => {
            ControlFlow::Break(LegacyWire::BoardSourceGrant { name, level, hash })
        }
        Request::BoardSourceMove { name, id, column } => {
            ControlFlow::Break(LegacyWire::BoardSourceMove { name, id, column })
        }
        Request::FilesList { root, path } => {
            ControlFlow::Break(LegacyWire::FilesList { root, path })
        }
        Request::FileRead { root, path } => ControlFlow::Break(LegacyWire::FileRead { root, path }),
        Request::FileWrite {
            root,
            path,
            text,
            hash,
        } => ControlFlow::Break(LegacyWire::FileWrite {
            root,
            path,
            text,
            hash,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_9(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::FilesSearch {
            root,
            query,
            path,
            names,
        } => ControlFlow::Break(LegacyWire::FilesSearch {
            root,
            query,
            path,
            names,
        }),
        Request::AcpAgentStatus { name } => ControlFlow::Break(LegacyWire::AcpAgentStatus { name }),
        Request::AcpAgentGrant { name, hash } => {
            ControlFlow::Break(LegacyWire::AcpAgentGrant { name, hash })
        }
        Request::AcpAgents => ControlFlow::Break(LegacyWire::AcpAgents),
        Request::AcpAgentCheck { entry, confirmed } => {
            ControlFlow::Break(LegacyWire::AcpAgentCheck { entry, confirmed })
        }
        Request::AcpAgentAdd { entry } => ControlFlow::Break(LegacyWire::AcpAgentAdd { entry }),
        Request::AcpAgentLogin { name, project } => {
            ControlFlow::Break(LegacyWire::AcpAgentLogin { name, project })
        }
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_10(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::AcpAgentSignIn {
            name,
            method,
            project,
        } => ControlFlow::Break(LegacyWire::AcpAgentSignIn {
            name,
            method,
            project,
        }),
        Request::AcpAgentSignInState { attempt, callback } => {
            ControlFlow::Break(LegacyWire::AcpAgentSignInState { attempt, callback })
        }
        Request::AcpAgentSignInCancel { attempt } => {
            ControlFlow::Break(LegacyWire::AcpAgentSignInCancel { attempt })
        }
        Request::AcpAgentSignOut { name } => {
            ControlFlow::Break(LegacyWire::AcpAgentSignOut { name })
        }
        Request::AcpAgentTry { name, cancel } => {
            ControlFlow::Break(LegacyWire::AcpAgentTry { name, cancel })
        }
        Request::ExtensionsList => ControlFlow::Break(LegacyWire::ExtensionsList),
        Request::ExtensionsMcpAdd {
            name,
            command,
            project,
            home_only,
        } => ControlFlow::Break(LegacyWire::ExtensionsMcpAdd {
            name,
            command,
            project,
            home_only,
        }),
        Request::ExtensionsMcpRemove { name } => {
            ControlFlow::Break(LegacyWire::ExtensionsMcpRemove { name })
        }
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_11(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::ExtensionsItemFiles { id } => {
            ControlFlow::Break(LegacyWire::ExtensionsItemFiles { id })
        }
        Request::ExtensionsItemRead { id, path } => {
            ControlFlow::Break(LegacyWire::ExtensionsItemRead { id, path })
        }
        Request::ExtensionsItemSave {
            id,
            path,
            text,
            base,
        } => ControlFlow::Break(LegacyWire::ExtensionsItemSave {
            id,
            path,
            text,
            base,
        }),
        Request::ExtensionsSkillNew {
            name,
            description,
            hook,
        } => ControlFlow::Break(LegacyWire::ExtensionsSkillNew {
            name,
            description,
            hook,
        }),
        Request::ExtensionsItemRemove { id } => {
            ControlFlow::Break(LegacyWire::ExtensionsItemRemove { id })
        }
        Request::QuitSettings { patch } => ControlFlow::Break(LegacyWire::QuitSettings { patch }),
        Request::GitProviders { login, logout } => {
            ControlFlow::Break(LegacyWire::GitProviders { login, logout })
        }
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_12(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::Layout { args } => ControlFlow::Break(LegacyWire::Layout { args }),
        Request::WidgetList => ControlFlow::Break(LegacyWire::WidgetList),
        Request::WidgetRun { name, session } => {
            ControlFlow::Break(LegacyWire::WidgetRun { name, session })
        }
        Request::WidgetAct {
            name,
            session,
            row,
            ran_at_ms,
            text,
            target,
            hash,
            frame,
        } => ControlFlow::Break(LegacyWire::WidgetAct {
            name,
            session,
            row,
            ran_at_ms,
            text,
            target,
            hash,
            frame,
        }),
        Request::WidgetPage { name } => ControlFlow::Break(LegacyWire::WidgetPage { name }),
        Request::WidgetPageData { name, hash } => {
            ControlFlow::Break(LegacyWire::WidgetPageData { name, hash })
        }
        Request::Plugin { action } => ControlFlow::Break(LegacyWire::Plugin { action }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_13(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::Trigger { action } => ControlFlow::Break(LegacyWire::Trigger { action }),
        Request::ProjectCreate { name, parent } => {
            ControlFlow::Break(LegacyWire::ProjectCreate { name, parent })
        }
        Request::ProjectClone { url, parent } => {
            ControlFlow::Break(LegacyWire::ProjectClone { url, parent })
        }
        Request::ProjectCloneState { job } => {
            ControlFlow::Break(LegacyWire::ProjectCloneState { job })
        }
        Request::ProjectCloneCancel { job } => {
            ControlFlow::Break(LegacyWire::ProjectCloneCancel { job })
        }
        Request::OpenInEditor { path, line, app } => {
            ControlFlow::Break(LegacyWire::OpenInEditor { path, line, app })
        }
        Request::EditorApps => ControlFlow::Break(LegacyWire::EditorApps),
        Request::ProjectIconSet { project, data_b64 } => {
            ControlFlow::Break(LegacyWire::ProjectIconSet { project, data_b64 })
        }
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_14(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::ProjectIconGet { project } => {
            ControlFlow::Break(LegacyWire::ProjectIconGet { project })
        }
        Request::ProjectFolders => ControlFlow::Break(LegacyWire::ProjectFolders),
        Request::ProjectLocate { from, to } => {
            ControlFlow::Break(LegacyWire::ProjectLocate { from, to })
        }
        Request::ScheduleList => ControlFlow::Break(LegacyWire::ScheduleList),
        Request::ScheduleAdd {
            run,
            at,
            daily,
            replace,
            days,
        } => ControlFlow::Break(LegacyWire::ScheduleAdd {
            run,
            at,
            daily,
            replace,
            days,
        }),
        Request::ScheduleRemove { id } => ControlFlow::Break(LegacyWire::ScheduleRemove { id }),
        Request::ScheduleRunNow { id } => ControlFlow::Break(LegacyWire::ScheduleRunNow { id }),
        Request::SchedulePause { id, paused } => {
            ControlFlow::Break(LegacyWire::SchedulePause { id, paused })
        }
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_15(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::SchedulePrecheck { id, command } => {
            ControlFlow::Break(LegacyWire::SchedulePrecheck { id, command })
        }
        Request::Routine { action } => ControlFlow::Break(LegacyWire::Routine { action }),
        Request::SchedulePropose {
            who,
            when,
            task,
            level,
        } => ControlFlow::Break(LegacyWire::SchedulePropose {
            who,
            when,
            task,
            level,
        }),
        Request::TriggerPropose {
            name,
            on,
            github,
            kind,
            task,
        } => ControlFlow::Break(LegacyWire::TriggerPropose {
            name,
            on,
            github,
            kind,
            task,
        }),
        Request::SkillPropose {
            name,
            content,
            item,
        } => ControlFlow::Break(LegacyWire::SkillPropose {
            name,
            content,
            item,
        }),
        Request::SkillUndo { name } => ControlFlow::Break(LegacyWire::SkillUndo { name }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_16(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::ReceiptUndo { id } => ControlFlow::Break(LegacyWire::ReceiptUndo { id }),
        Request::BotOffer { name, job, why } => {
            ControlFlow::Break(LegacyWire::BotOffer { name, job, why })
        }
        Request::BotFaceSet {
            id,
            file,
            image_b64,
            accent,
            extra,
        } => ControlFlow::Break(LegacyWire::BotFaceSet {
            id,
            file,
            image_b64,
            accent,
            extra,
        }),
        Request::BotFaceClear { id } => ControlFlow::Break(LegacyWire::BotFaceClear { id }),
        Request::BotFaceUpload {
            id,
            upload,
            offset,
            chunk_b64,
            last,
            sha256,
        } => ControlFlow::Break(LegacyWire::BotFaceUpload {
            id,
            upload,
            offset,
            chunk_b64,
            last,
            sha256,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_17(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::BotFaceGet { id, stage, sha16 } => {
            ControlFlow::Break(LegacyWire::BotFaceGet { id, stage, sha16 })
        }
        Request::BotFacePropose {
            bot,
            file,
            accent,
            extra,
        } => ControlFlow::Break(LegacyWire::BotFacePropose {
            bot,
            file,
            accent,
            extra,
        }),
        Request::BotTemplates => ControlFlow::Break(LegacyWire::BotTemplates),
        Request::BotTemplateInstall {
            target,
            place,
            item,
            parts,
            confirmed,
            import,
            review_all,
        } => ControlFlow::Break(LegacyWire::BotTemplateInstall {
            target,
            place,
            item,
            parts,
            confirmed,
            import,
            review_all,
        }),
        Request::BotExport {
            bot,
            out_dir,
            with_memory,
        } => ControlFlow::Break(LegacyWire::BotExport {
            bot,
            out_dir,
            with_memory,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_18(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::BotMemory {
            operation,
            text,
            topic,
            user,
            from_user,
        } => ControlFlow::Break(LegacyWire::BotMemory {
            operation,
            text,
            topic,
            user,
            from_user,
        }),
        Request::ScheduleChange { id, change } => {
            ControlFlow::Break(LegacyWire::ScheduleChange { id, change })
        }
        Request::TeamOpen { name, level } => {
            ControlFlow::Break(LegacyWire::TeamOpen { name, level })
        }
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_19(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::Task {
            operation,
            id,
            text,
            accept,
            project,
            path,
            session,
            cites,
            all,
            level,
            who,
            due,
            effort,
            package,
            why,
            account,
            after,
            item,
        } => ControlFlow::Break(LegacyWire::Task {
            operation,
            id,
            text,
            accept,
            project,
            path,
            session,
            cites,
            all,
            level,
            who,
            due,
            effort,
            package,
            why,
            account,
            after,
            item,
        }),
        Request::Role {
            operation,
            role,
            name,
            why,
        } => ControlFlow::Break(LegacyWire::Role {
            operation,
            role,
            name,
            why,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_20(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::Note {
            operation,
            id,
            text,
            scope,
            task,
            lesson,
        } => ControlFlow::Break(LegacyWire::Note {
            operation,
            id,
            text,
            scope,
            task,
            lesson,
        }),
        Request::RoomSend {
            to,
            thread,
            body,
            ask,
            project,
        } => ControlFlow::Break(LegacyWire::RoomSend {
            to,
            thread,
            body,
            ask,
            project,
        }),
        Request::RoomReply {
            message,
            body,
            project,
        } => ControlFlow::Break(LegacyWire::RoomReply {
            message,
            body,
            project,
        }),
        Request::RoomCheck { project } => ControlFlow::Break(LegacyWire::RoomCheck { project }),
        Request::RoomThread { thread, project } => {
            ControlFlow::Break(LegacyWire::RoomThread { thread, project })
        }
        other => ControlFlow::Continue(other),
    }
}

fn to_legacy_part_21(req: Request) -> ControlFlow<LegacyWire, Request> {
    match req {
        Request::RoomRead {
            project,
            since,
            log,
        } => ControlFlow::Break(LegacyWire::RoomRead {
            project,
            since,
            log,
        }),
        Request::RoomPin {
            project,
            message,
            pinned,
        } => ControlFlow::Break(LegacyWire::RoomPin {
            project,
            message,
            pinned,
        }),
        Request::RoomAnswer {
            ask,
            give_up,
            project,
        } => ControlFlow::Break(LegacyWire::RoomAnswer {
            ask,
            give_up,
            project,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn into_legacy(mut req: Request) -> LegacyWire {
    for step in [
        to_legacy_part_0 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_1 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_2 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_3 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_4 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_5 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_6 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_7 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_8 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_9 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_10 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_11 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_12 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_13 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_14 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_15 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_16 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_17 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_18 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_19 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_20 as fn(Request) -> ControlFlow<LegacyWire, Request>,
        to_legacy_part_21 as fn(Request) -> ControlFlow<LegacyWire, Request>,
    ] {
        match step(req) {
            ControlFlow::Break(w) => return w,
            ControlFlow::Continue(r) => req = r,
        }
    }
    unreachable!("domain sub-enums are serialized directly")
}

fn from_legacy_part_0(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::PrChip { id } => ControlFlow::Break(Request::PrChip { id }),
        LegacyWire::PrLive { url } => ControlFlow::Break(Request::PrLive { url }),
        LegacyWire::PrLiveSet { on, offered } => {
            ControlFlow::Break(Request::PrLiveSet { on, offered })
        }
        LegacyWire::PrWatch { url, on } => ControlFlow::Break(Request::PrWatch { url, on }),
        LegacyWire::PrFront { front } => ControlFlow::Break(Request::PrFront { front }),
        LegacyWire::PrView { url } => ControlFlow::Break(Request::PrView { url }),
        LegacyWire::PrList { issues } => ControlFlow::Break(Request::PrList { issues }),
        LegacyWire::PrMerge { url, method, head } => {
            ControlFlow::Break(Request::PrMerge { url, method, head })
        }
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_1(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::PrBranch { path } => ControlFlow::Break(Request::PrBranch { path }),
        LegacyWire::GitPush { session, shown } => {
            ControlFlow::Break(Request::GitPush { session, shown })
        }
        LegacyWire::PrDraft { session } => ControlFlow::Break(Request::PrDraft { session }),
        LegacyWire::PrWrite { session, commit } => {
            ControlFlow::Break(Request::PrWrite { session, commit })
        }
        LegacyWire::PrWriteCancel { session } => {
            ControlFlow::Break(Request::PrWriteCancel { session })
        }
        LegacyWire::CommitDraft { session } => ControlFlow::Break(Request::CommitDraft { session }),
        LegacyWire::GitCommit {
            session,
            message,
            head,
            changes,
        } => ControlFlow::Break(Request::GitCommit {
            session,
            message,
            head,
            changes,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_2(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::PrCreate {
            session,
            shown,
            title,
            body,
            base,
            draft,
        } => ControlFlow::Break(Request::PrCreate {
            session,
            shown,
            title,
            body,
            base,
            draft,
        }),
        LegacyWire::LibsResolve { urls, requester } => {
            ControlFlow::Break(Request::LibsResolve { urls, requester })
        }
        LegacyWire::LibsEntry { sha384 } => ControlFlow::Break(Request::LibsEntry { sha384 }),
        LegacyWire::AccountList => ControlFlow::Break(Request::AccountList),
        LegacyWire::AccountCheck { agent, force } => {
            ControlFlow::Break(Request::AccountCheck { agent, force })
        }
        LegacyWire::AccountAdd { agent, label } => {
            ControlFlow::Break(Request::AccountAdd { agent, label })
        }
        LegacyWire::AccountRename { agent, id, label } => {
            ControlFlow::Break(Request::AccountRename { agent, id, label })
        }
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_3(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::AccountUsage { limits, refresh } => {
            ControlFlow::Break(Request::AccountUsage { limits, refresh })
        }
        LegacyWire::CodexResetRead { account } => {
            ControlFlow::Break(Request::CodexResetRead { account })
        }
        LegacyWire::CodexResetUse { account, reason } => {
            ControlFlow::Break(Request::CodexResetUse { account, reason })
        }
        LegacyWire::CodexResetLog => ControlFlow::Break(Request::CodexResetLog),
        LegacyWire::UsageDetail {
            days,
            account,
            sessions,
        } => ControlFlow::Break(Request::UsageDetail {
            days,
            account,
            sessions,
        }),
        LegacyWire::UserCommands { kind } => ControlFlow::Break(Request::UserCommands { kind }),
        LegacyWire::AccountRemove {
            agent,
            id,
            step,
            leftovers,
        } => ControlFlow::Break(Request::AccountRemove {
            agent,
            id,
            step,
            leftovers,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_4(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::AccountSignIn { agent, label, id } => {
            ControlFlow::Break(Request::AccountSignIn { agent, label, id })
        }
        LegacyWire::AccountSignInCode { attempt, code } => {
            ControlFlow::Break(Request::AccountSignInCode { attempt, code })
        }
        LegacyWire::AccountSignInCancel { attempt } => {
            ControlFlow::Break(Request::AccountSignInCancel { attempt })
        }
        LegacyWire::AccountSignInState { attempt } => {
            ControlFlow::Break(Request::AccountSignInState { attempt })
        }
        LegacyWire::AgentUpdateStart { tool } => {
            ControlFlow::Break(Request::AgentUpdateStart { tool })
        }
        LegacyWire::AgentUpdateCancel { tool } => {
            ControlFlow::Break(Request::AgentUpdateCancel { tool })
        }
        LegacyWire::AgentUpdateState => ControlFlow::Break(Request::AgentUpdateState),
        LegacyWire::AgentModels => ControlFlow::Break(Request::AgentModels),
        LegacyWire::FirstRun => ControlFlow::Break(Request::FirstRun),
        LegacyWire::ProblemFix { id, fix } => ControlFlow::Break(Request::ProblemFix { id, fix }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_5(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::Worktree {
            operation,
            project,
            path,
            branch,
            base,
            label,
            from,
            confirm,
        } => ControlFlow::Break(Request::Worktree {
            operation,
            project,
            path,
            branch,
            base,
            label,
            from,
            confirm,
        }),
        LegacyWire::BoardSnapshot => ControlFlow::Break(Request::BoardSnapshot),
        LegacyWire::BoardSeen { id, completion_seq } => {
            ControlFlow::Break(Request::BoardSeen { id, completion_seq })
        }
        LegacyWire::BoardPut {
            id,
            title,
            note,
            session_id,
            column,
        } => ControlFlow::Break(Request::BoardPut {
            id,
            title,
            note,
            session_id,
            column,
        }),
        LegacyWire::BoardDelete { id } => ControlFlow::Break(Request::BoardDelete { id }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_6(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::BoardMove { source, id, column } => {
            ControlFlow::Break(Request::BoardMove { source, id, column })
        }
        LegacyWire::BoardResolve {
            identity,
            updated_at,
        } => ControlFlow::Break(Request::BoardResolve {
            identity,
            updated_at,
        }),
        LegacyWire::BoardColumnsPut { revision, columns } => {
            ControlFlow::Break(Request::BoardColumnsPut { revision, columns })
        }
        LegacyWire::BoardSettingsPut {
            revision,
            stale_minutes,
            turn_end_nudge,
            done_days,
        } => ControlFlow::Break(Request::BoardSettingsPut {
            revision,
            stale_minutes,
            turn_end_nudge,
            done_days,
        }),
        LegacyWire::BoardTaskPut {
            id,
            group,
            reference,
            receipt,
            waits_on,
            attachments,
        } => ControlFlow::Break(Request::BoardTaskPut {
            id,
            group,
            reference,
            receipt,
            waits_on,
            attachments,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_7(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::BoardUndo { id } => ControlFlow::Break(Request::BoardUndo { id }),
        LegacyWire::BoardDone { id, receipt } => {
            ControlFlow::Break(Request::BoardDone { id, receipt })
        }
        LegacyWire::BoardAdd {
            title,
            group,
            reference,
            waits_on,
            attachments,
        } => ControlFlow::Break(Request::BoardAdd {
            title,
            group,
            reference,
            waits_on,
            attachments,
        }),
        LegacyWire::BoardSelf => ControlFlow::Break(Request::BoardSelf),
        LegacyWire::TreeGet => ControlFlow::Break(Request::TreeGet),
        LegacyWire::TreeEdit { edit } => ControlFlow::Break(Request::TreeEdit { edit }),
        LegacyWire::Stop => ControlFlow::Break(Request::Stop),
        LegacyWire::Exit => ControlFlow::Break(Request::Exit),
        LegacyWire::ExitIfIdle { holder_floor } => {
            ControlFlow::Break(Request::ExitIfIdle { holder_floor })
        }
        LegacyWire::ExitBlockers { holder_floor } => {
            ControlFlow::Break(Request::ExitBlockers { holder_floor })
        }
        LegacyWire::WindowAuth => ControlFlow::Break(Request::WindowAuth),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_8(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::BoardSourceStatus { name } => {
            ControlFlow::Break(Request::BoardSourceStatus { name })
        }
        LegacyWire::BoardSourceGrant { name, level, hash } => {
            ControlFlow::Break(Request::BoardSourceGrant { name, level, hash })
        }
        LegacyWire::BoardSourceMove { name, id, column } => {
            ControlFlow::Break(Request::BoardSourceMove { name, id, column })
        }
        LegacyWire::FilesList { root, path } => {
            ControlFlow::Break(Request::FilesList { root, path })
        }
        LegacyWire::FileRead { root, path } => ControlFlow::Break(Request::FileRead { root, path }),
        LegacyWire::FileWrite {
            root,
            path,
            text,
            hash,
        } => ControlFlow::Break(Request::FileWrite {
            root,
            path,
            text,
            hash,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_9(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::FilesSearch {
            root,
            query,
            path,
            names,
        } => ControlFlow::Break(Request::FilesSearch {
            root,
            query,
            path,
            names,
        }),
        LegacyWire::AcpAgentStatus { name } => ControlFlow::Break(Request::AcpAgentStatus { name }),
        LegacyWire::AcpAgentGrant { name, hash } => {
            ControlFlow::Break(Request::AcpAgentGrant { name, hash })
        }
        LegacyWire::AcpAgents => ControlFlow::Break(Request::AcpAgents),
        LegacyWire::AcpAgentCheck { entry, confirmed } => {
            ControlFlow::Break(Request::AcpAgentCheck { entry, confirmed })
        }
        LegacyWire::AcpAgentAdd { entry } => ControlFlow::Break(Request::AcpAgentAdd { entry }),
        LegacyWire::AcpAgentLogin { name, project } => {
            ControlFlow::Break(Request::AcpAgentLogin { name, project })
        }
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_10(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::AcpAgentSignIn {
            name,
            method,
            project,
        } => ControlFlow::Break(Request::AcpAgentSignIn {
            name,
            method,
            project,
        }),
        LegacyWire::AcpAgentSignInState { attempt, callback } => {
            ControlFlow::Break(Request::AcpAgentSignInState { attempt, callback })
        }
        LegacyWire::AcpAgentSignInCancel { attempt } => {
            ControlFlow::Break(Request::AcpAgentSignInCancel { attempt })
        }
        LegacyWire::AcpAgentSignOut { name } => {
            ControlFlow::Break(Request::AcpAgentSignOut { name })
        }
        LegacyWire::AcpAgentTry { name, cancel } => {
            ControlFlow::Break(Request::AcpAgentTry { name, cancel })
        }
        LegacyWire::ExtensionsList => ControlFlow::Break(Request::ExtensionsList),
        LegacyWire::ExtensionsMcpAdd {
            name,
            command,
            project,
            home_only,
        } => ControlFlow::Break(Request::ExtensionsMcpAdd {
            name,
            command,
            project,
            home_only,
        }),
        LegacyWire::ExtensionsMcpRemove { name } => {
            ControlFlow::Break(Request::ExtensionsMcpRemove { name })
        }
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_11(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::ExtensionsItemFiles { id } => {
            ControlFlow::Break(Request::ExtensionsItemFiles { id })
        }
        LegacyWire::ExtensionsItemRead { id, path } => {
            ControlFlow::Break(Request::ExtensionsItemRead { id, path })
        }
        LegacyWire::ExtensionsItemSave {
            id,
            path,
            text,
            base,
        } => ControlFlow::Break(Request::ExtensionsItemSave {
            id,
            path,
            text,
            base,
        }),
        LegacyWire::ExtensionsSkillNew {
            name,
            description,
            hook,
        } => ControlFlow::Break(Request::ExtensionsSkillNew {
            name,
            description,
            hook,
        }),
        LegacyWire::ExtensionsItemRemove { id } => {
            ControlFlow::Break(Request::ExtensionsItemRemove { id })
        }
        LegacyWire::QuitSettings { patch } => ControlFlow::Break(Request::QuitSettings { patch }),
        LegacyWire::GitProviders { login, logout } => {
            ControlFlow::Break(Request::GitProviders { login, logout })
        }
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_12(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::Layout { args } => ControlFlow::Break(Request::Layout { args }),
        LegacyWire::WidgetList => ControlFlow::Break(Request::WidgetList),
        LegacyWire::WidgetRun { name, session } => {
            ControlFlow::Break(Request::WidgetRun { name, session })
        }
        LegacyWire::WidgetAct {
            name,
            session,
            row,
            ran_at_ms,
            text,
            target,
            hash,
            frame,
        } => ControlFlow::Break(Request::WidgetAct {
            name,
            session,
            row,
            ran_at_ms,
            text,
            target,
            hash,
            frame,
        }),
        LegacyWire::WidgetPage { name } => ControlFlow::Break(Request::WidgetPage { name }),
        LegacyWire::WidgetPageData { name, hash } => {
            ControlFlow::Break(Request::WidgetPageData { name, hash })
        }
        LegacyWire::Plugin { action } => ControlFlow::Break(Request::Plugin { action }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_13(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::Trigger { action } => ControlFlow::Break(Request::Trigger { action }),
        LegacyWire::ProjectCreate { name, parent } => {
            ControlFlow::Break(Request::ProjectCreate { name, parent })
        }
        LegacyWire::ProjectClone { url, parent } => {
            ControlFlow::Break(Request::ProjectClone { url, parent })
        }
        LegacyWire::ProjectCloneState { job } => {
            ControlFlow::Break(Request::ProjectCloneState { job })
        }
        LegacyWire::ProjectCloneCancel { job } => {
            ControlFlow::Break(Request::ProjectCloneCancel { job })
        }
        LegacyWire::OpenInEditor { path, line, app } => {
            ControlFlow::Break(Request::OpenInEditor { path, line, app })
        }
        LegacyWire::EditorApps => ControlFlow::Break(Request::EditorApps),
        LegacyWire::ProjectIconSet { project, data_b64 } => {
            ControlFlow::Break(Request::ProjectIconSet { project, data_b64 })
        }
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_14(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::ProjectIconGet { project } => {
            ControlFlow::Break(Request::ProjectIconGet { project })
        }
        LegacyWire::ProjectFolders => ControlFlow::Break(Request::ProjectFolders),
        LegacyWire::ProjectLocate { from, to } => {
            ControlFlow::Break(Request::ProjectLocate { from, to })
        }
        LegacyWire::ScheduleList => ControlFlow::Break(Request::ScheduleList),
        LegacyWire::ScheduleAdd {
            run,
            at,
            daily,
            replace,
            days,
        } => ControlFlow::Break(Request::ScheduleAdd {
            run,
            at,
            daily,
            replace,
            days,
        }),
        LegacyWire::ScheduleRemove { id } => ControlFlow::Break(Request::ScheduleRemove { id }),
        LegacyWire::ScheduleRunNow { id } => ControlFlow::Break(Request::ScheduleRunNow { id }),
        LegacyWire::SchedulePause { id, paused } => {
            ControlFlow::Break(Request::SchedulePause { id, paused })
        }
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_15(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::SchedulePrecheck { id, command } => {
            ControlFlow::Break(Request::SchedulePrecheck { id, command })
        }
        LegacyWire::Routine { action } => ControlFlow::Break(Request::Routine { action }),
        LegacyWire::SchedulePropose {
            who,
            when,
            task,
            level,
        } => ControlFlow::Break(Request::SchedulePropose {
            who,
            when,
            task,
            level,
        }),
        LegacyWire::TriggerPropose {
            name,
            on,
            github,
            kind,
            task,
        } => ControlFlow::Break(Request::TriggerPropose {
            name,
            on,
            github,
            kind,
            task,
        }),
        LegacyWire::SkillPropose {
            name,
            content,
            item,
        } => ControlFlow::Break(Request::SkillPropose {
            name,
            content,
            item,
        }),
        LegacyWire::SkillUndo { name } => ControlFlow::Break(Request::SkillUndo { name }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_16(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::ReceiptUndo { id } => ControlFlow::Break(Request::ReceiptUndo { id }),
        LegacyWire::BotOffer { name, job, why } => {
            ControlFlow::Break(Request::BotOffer { name, job, why })
        }
        LegacyWire::BotFaceSet {
            id,
            file,
            image_b64,
            accent,
            extra,
        } => ControlFlow::Break(Request::BotFaceSet {
            id,
            file,
            image_b64,
            accent,
            extra,
        }),
        LegacyWire::BotFaceClear { id } => ControlFlow::Break(Request::BotFaceClear { id }),
        LegacyWire::BotFaceUpload {
            id,
            upload,
            offset,
            chunk_b64,
            last,
            sha256,
        } => ControlFlow::Break(Request::BotFaceUpload {
            id,
            upload,
            offset,
            chunk_b64,
            last,
            sha256,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_17(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::BotFaceGet { id, stage, sha16 } => {
            ControlFlow::Break(Request::BotFaceGet { id, stage, sha16 })
        }
        LegacyWire::BotFacePropose {
            bot,
            file,
            accent,
            extra,
        } => ControlFlow::Break(Request::BotFacePropose {
            bot,
            file,
            accent,
            extra,
        }),
        LegacyWire::BotTemplates => ControlFlow::Break(Request::BotTemplates),
        LegacyWire::BotTemplateInstall {
            target,
            place,
            item,
            parts,
            confirmed,
            import,
            review_all,
        } => ControlFlow::Break(Request::BotTemplateInstall {
            target,
            place,
            item,
            parts,
            confirmed,
            import,
            review_all,
        }),
        LegacyWire::BotExport {
            bot,
            out_dir,
            with_memory,
        } => ControlFlow::Break(Request::BotExport {
            bot,
            out_dir,
            with_memory,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_18(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::BotMemory {
            operation,
            text,
            topic,
            user,
            from_user,
        } => ControlFlow::Break(Request::BotMemory {
            operation,
            text,
            topic,
            user,
            from_user,
        }),
        LegacyWire::ScheduleChange { id, change } => {
            ControlFlow::Break(Request::ScheduleChange { id, change })
        }
        LegacyWire::TeamOpen { name, level } => {
            ControlFlow::Break(Request::TeamOpen { name, level })
        }
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_19(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::Task {
            operation,
            id,
            text,
            accept,
            project,
            path,
            session,
            cites,
            all,
            level,
            who,
            due,
            effort,
            package,
            why,
            account,
            after,
            item,
        } => ControlFlow::Break(Request::Task {
            operation,
            id,
            text,
            accept,
            project,
            path,
            session,
            cites,
            all,
            level,
            who,
            due,
            effort,
            package,
            why,
            account,
            after,
            item,
        }),
        LegacyWire::Role {
            operation,
            role,
            name,
            why,
        } => ControlFlow::Break(Request::Role {
            operation,
            role,
            name,
            why,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_20(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::Note {
            operation,
            id,
            text,
            scope,
            task,
            lesson,
        } => ControlFlow::Break(Request::Note {
            operation,
            id,
            text,
            scope,
            task,
            lesson,
        }),
        LegacyWire::RoomSend {
            to,
            thread,
            body,
            ask,
            project,
        } => ControlFlow::Break(Request::RoomSend {
            to,
            thread,
            body,
            ask,
            project,
        }),
        LegacyWire::RoomReply {
            message,
            body,
            project,
        } => ControlFlow::Break(Request::RoomReply {
            message,
            body,
            project,
        }),
        LegacyWire::RoomCheck { project } => ControlFlow::Break(Request::RoomCheck { project }),
        LegacyWire::RoomThread { thread, project } => {
            ControlFlow::Break(Request::RoomThread { thread, project })
        }
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy_part_21(wire: LegacyWire) -> ControlFlow<Request, LegacyWire> {
    match wire {
        LegacyWire::RoomRead {
            project,
            since,
            log,
        } => ControlFlow::Break(Request::RoomRead {
            project,
            since,
            log,
        }),
        LegacyWire::RoomPin {
            project,
            message,
            pinned,
        } => ControlFlow::Break(Request::RoomPin {
            project,
            message,
            pinned,
        }),
        LegacyWire::RoomAnswer {
            ask,
            give_up,
            project,
        } => ControlFlow::Break(Request::RoomAnswer {
            ask,
            give_up,
            project,
        }),
        other => ControlFlow::Continue(other),
    }
}

fn from_legacy(mut wire: LegacyWire) -> Request {
    for step in [
        from_legacy_part_0 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_1 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_2 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_3 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_4 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_5 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_6 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_7 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_8 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_9 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_10 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_11 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_12 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_13 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_14 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_15 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_16 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_17 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_18 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_19 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_20 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
        from_legacy_part_21 as fn(LegacyWire) -> ControlFlow<Request, LegacyWire>,
    ] {
        match step(wire) {
            ControlFlow::Break(r) => return r,
            ControlFlow::Continue(w) => wire = w,
        }
    }
    unreachable!("every LegacyWire variant maps to Request")
}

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

impl Serialize for Request {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Machine(req) => req.serialize(serializer),
            Self::Token(req) => req.serialize(serializer),
            Self::Permission(req) => req.serialize(serializer),
            Self::Approval(req) => req.serialize(serializer),
            Self::Session(req) => req.serialize(serializer),
            Self::Chat(req) => req.serialize(serializer),
            legacy => into_legacy(legacy.clone()).serialize(serializer),
        }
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
                let (op, mut fields) = read_unique_map(map, "op")?;
                let op_str = op.as_str();
                if MACHINE_ALL_OPS.contains(&op_str) {
                    fields.insert("op".into(), Value::String(op));
                    serde_json::from_value::<MachineReq>(Value::Object(fields))
                        .map(Request::Machine)
                        .map_err(de::Error::custom)
                } else if TOKEN_ALL_OPS.contains(&op_str) {
                    fields.insert("op".into(), Value::String(op));
                    serde_json::from_value::<TokenReq>(Value::Object(fields))
                        .map(Request::Token)
                        .map_err(de::Error::custom)
                } else if PERMISSION_ALL_OPS.contains(&op_str) {
                    fields.insert("op".into(), Value::String(op));
                    serde_json::from_value::<PermissionReq>(Value::Object(fields))
                        .map(Request::Permission)
                        .map_err(de::Error::custom)
                } else if APPROVAL_ALL_OPS.contains(&op_str) {
                    fields.insert("op".into(), Value::String(op));
                    serde_json::from_value::<ApprovalReq>(Value::Object(fields))
                        .map(Request::Approval)
                        .map_err(de::Error::custom)
                } else if SESSION_ALL_OPS.contains(&op_str) {
                    fields.insert("op".into(), Value::String(op));
                    serde_json::from_value::<SessionReq>(Value::Object(fields))
                        .map(Request::Session)
                        .map_err(de::Error::custom)
                } else if CHAT_ALL_OPS.contains(&op_str) {
                    fields.insert("op".into(), Value::String(op));
                    serde_json::from_value::<ChatReq>(Value::Object(fields))
                        .map(Request::Chat)
                        .map_err(de::Error::custom)
                } else if LEGACY_ALL_OPS.contains(&op_str) {
                    fields.insert("op".into(), Value::String(op));
                    serde_json::from_value::<LegacyWire>(Value::Object(fields))
                        .map(from_legacy)
                        .map_err(de::Error::custom)
                } else {
                    Err(de::Error::unknown_variant(op_str, ALL_OPS))
                }
            }
        }

        deserializer.deserialize_map(RequestVisitor)
    }
}
