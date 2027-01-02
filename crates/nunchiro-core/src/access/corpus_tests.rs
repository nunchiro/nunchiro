//! Complete 241-variant `Request` corpus + dynamic/nested cases + snapshot freshness test.
//!
//! Completeness is enforced at compile time by an exhaustive `match` with NO `_` arm.

use super::*;
use crate::api::{
    AgentKind, BoardReq, LifetimePatch, PermissionChoice, RemoveStep, Request, ScheduleReq,
    StartSession, TreeReq, WidgetReq,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const SNAPSHOT_FILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/api/access/requests.snap"
);

pub(super) fn sample_start(kind: AgentKind) -> StartSession {
    StartSession {
        kind,
        project: PathBuf::from("/tmp/nunchiro-corpus-project"),
        worktree: false,
        label: "corpus".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        account: None,
        permission_mode: None,
    }
}

pub(super) fn sample_start_req(kind: AgentKind) -> Request {
    Request::Session(crate::api::SessionReq::Start {
        session: sample_start(kind),
        folder: None,
        env: BTreeMap::new(),
        receipt: None,
    })
}

pub(super) fn sample_acp_entry() -> crate::acp::config::Entry {
    crate::acp::config::Entry {
        name: "demo".into(),
        command: "/usr/bin/true".into(),
        args: vec![],
        env: vec![],
        display: None,
    }
}

pub(super) fn sample_shown() -> crate::git_write::Shown {
    crate::git_write::Shown {
        head: "0000000000000000000000000000000000000000".into(),
        remote: "origin".into(),
        branch: "main".into(),
        ahead: 1,
        key: "k".into(),
    }
}

pub(super) fn sample_schedule_run() -> crate::schedule::Run {
    crate::schedule::Run {
        kind: AgentKind::Claude,
        project: PathBuf::from("/tmp/nunchiro-corpus-project"),
        label: "nightly".into(),
        model: None,
        effort: None,
        task: None,
        teammate: None,
        level: None,
    }
}

pub(super) fn sample_remote_caller() -> crate::machines::Caller {
    crate::machines::Caller {
        id: "remote-caller-1".into(),
        project: PathBuf::from("/tmp/nunchiro-corpus-project"),
        permission_answers: false,
        after_reading: None,
        access: None,
    }
}

pub(super) fn sample_leads_any_patch() -> LifetimePatch {
    let mut features = BTreeMap::new();
    features.insert("accounts.leads_any".into(), serde_json::json!(true));
    LifetimePatch {
        features: Some(features),
        ..LifetimePatch::default()
    }
}

/// One canonical instance of every single `Request` variant (241 total), in strict
/// alphabetical order (`AccountAdd` .. `Worktree`).
pub(super) fn canonical_corpus() -> Vec<(&'static str, Request)> {
    let proj = PathBuf::from("/tmp/nunchiro-corpus-project");
    vec![
        (
            "AccountAdd",
            Request::AccountAdd {
                agent: crate::accounts::Agent::Claude,
                label: "work".into(),
            },
        ),
        (
            "AccountCheck",
            Request::AccountCheck {
                agent: crate::accounts::Agent::Claude,
                force: false,
            },
        ),
        ("AccountList", Request::AccountList),
        (
            "AccountRemove",
            Request::AccountRemove {
                agent: crate::accounts::Agent::Claude,
                id: "acct-1".into(),
                step: RemoveStep::Check,
                leftovers: false,
            },
        ),
        (
            "AccountRename",
            Request::AccountRename {
                agent: crate::accounts::Agent::Claude,
                id: "acct-1".into(),
                label: "renamed".into(),
            },
        ),
        (
            "AccountSignIn",
            Request::AccountSignIn {
                agent: crate::accounts::Agent::Claude,
                label: "work".into(),
                id: None,
            },
        ),
        (
            "AccountSignInCancel",
            Request::AccountSignInCancel {
                attempt: "att-1".into(),
            },
        ),
        (
            "AccountSignInCode",
            Request::AccountSignInCode {
                attempt: "att-1".into(),
                code: "123456".into(),
            },
        ),
        (
            "AccountSignInState",
            Request::AccountSignInState {
                attempt: "att-1".into(),
            },
        ),
        (
            "AccountUsage",
            Request::AccountUsage {
                limits: false,
                refresh: false,
                cached: false,
            },
        ),
        (
            "AcpAgentAdd",
            Request::AcpAgentAdd {
                entry: sample_acp_entry(),
            },
        ),
        (
            "AcpAgentCheck",
            Request::AcpAgentCheck {
                entry: sample_acp_entry(),
                confirmed: false,
            },
        ),
        (
            "AcpAgentGrant",
            Request::AcpAgentGrant {
                name: "demo".into(),
                hash: "deadbeef".into(),
            },
        ),
        (
            "AcpAgentLogin",
            Request::AcpAgentLogin {
                name: "demo".into(),
                project: proj.clone(),
            },
        ),
        (
            "AcpAgentSignIn",
            Request::AcpAgentSignIn {
                name: "demo".into(),
                method: "oauth".into(),
                project: None,
            },
        ),
        (
            "AcpAgentSignInCancel",
            Request::AcpAgentSignInCancel {
                attempt: "att-1".into(),
            },
        ),
        (
            "AcpAgentSignInState",
            Request::AcpAgentSignInState {
                attempt: "att-1".into(),
                callback: None,
            },
        ),
        (
            "AcpAgentSignOut",
            Request::AcpAgentSignOut {
                name: "demo".into(),
            },
        ),
        (
            "AcpAgentStatus",
            Request::AcpAgentStatus {
                name: "demo".into(),
            },
        ),
        (
            "AcpAgentTry",
            Request::AcpAgentTry {
                name: "demo".into(),
                cancel: false,
            },
        ),
        ("AcpAgents", Request::AcpAgents),
        (
            "AddMachine",
            Request::Machine(crate::api::MachineReq::AddMachine {
                alias: "peer".into(),
                host: "peer.local".into(),
                user: None,
                port: None,
                replace: false,
            }),
        ),
        (
            "Admit",
            Request::Machine(crate::api::MachineReq::Admit {
                cap: Some(4),
                start: Box::new(sample_start_req(AgentKind::Claude)),
            }),
        ),
        (
            "AgentCommandCheck",
            Request::Approval(crate::api::ApprovalReq::AgentCommandCheck {
                agent: AgentKind::Claude,
                path: "/usr/bin/true".into(),
                args: vec![],
                env: vec![],
            }),
        ),
        (
            "AgentCommandGrant",
            Request::Approval(crate::api::ApprovalReq::AgentCommandGrant {
                agent: AgentKind::Claude,
                hash: "deadbeef".into(),
            }),
        ),
        (
            "AgentCommandReset",
            Request::Approval(crate::api::ApprovalReq::AgentCommandReset {
                agent: AgentKind::Claude,
                draft_only: false,
            }),
        ),
        (
            "AgentCommandStatus",
            Request::Approval(crate::api::ApprovalReq::AgentCommandStatus {
                agent: AgentKind::Claude,
            }),
        ),
        (
            "AgentFailover",
            Request::Session(crate::api::SessionReq::AgentFailover {
                id: "s1".into(),
                account: None,
                model: None,
            }),
        ),
        (
            "AgentGet",
            Request::Session(crate::api::SessionReq::AgentGet { id: "s1".into() }),
        ),
        (
            "AgentKeys",
            Request::Session(crate::api::SessionReq::AgentKeys {
                id: "s1".into(),
                keys: vec!["enter".into()],
            }),
        ),
        (
            "AgentList",
            Request::Session(crate::api::SessionReq::AgentList { mine: false }),
        ),
        ("AgentModels", Request::AgentModels),
        (
            "AgentPermissionGet",
            Request::Permission(crate::api::PermissionReq::AgentPermissionGet),
        ),
        (
            "AgentPermissionSet",
            Request::Permission(crate::api::PermissionReq::AgentPermissionSet {
                agent: AgentKind::Claude,
                choice: PermissionChoice::Ask,
                acp_agent: None,
            }),
        ),
        (
            "AgentPrompt",
            Request::Session(crate::api::SessionReq::AgentPrompt {
                id: "s1".into(),
                text: "hello".into(),
            }),
        ),
        (
            "AgentRead",
            Request::Session(crate::api::SessionReq::AgentRead {
                id: "s1".into(),
                source: "screen".into(),
                lines: 20,
            }),
        ),
        (
            "AgentSend",
            Request::Session(crate::api::SessionReq::AgentSend {
                id: "s1".into(),
                text: "hello".into(),
            }),
        ),
        (
            "AgentUpdateCancel",
            Request::AgentUpdateCancel {
                tool: crate::agent_update::Tool::Claude,
            },
        ),
        (
            "AgentUpdateStart",
            Request::AgentUpdateStart {
                tool: crate::agent_update::Tool::Claude,
            },
        ),
        ("AgentUpdateState", Request::AgentUpdateState),
        (
            "Answer",
            Request::Approval(crate::api::ApprovalReq::Answer {
                item: "item-1".into(),
                answer: crate::queue::Answer::Deny,
                confirmed: false,
            }),
        ),
        (
            "ApprovalGrant",
            Request::Approval(crate::api::ApprovalReq::ApprovalGrant {
                name: "w1".into(),
                level: crate::approval::Level::Read,
                hash: "deadbeef".into(),
            }),
        ),
        (
            "ApprovalStatus",
            Request::Approval(crate::api::ApprovalReq::ApprovalStatus { name: "w1".into() }),
        ),
        (
            "BoardAdd",
            Request::Board(BoardReq::BoardAdd {
                title: "card".into(),
                group: None,
                reference: None,
                waits_on: None,
                attachments: None,
                work: None,
            }),
        ),
        (
            "BoardBrief",
            Request::Board(BoardReq::BoardBrief { id: "t".into() }),
        ),
        (
            "BoardColumnsPut",
            Request::Board(BoardReq::BoardColumnsPut {
                revision: "rev-1".into(),
                columns: vec![],
            }),
        ),
        (
            "BoardDelete",
            Request::Board(BoardReq::BoardDelete { id: "c1".into() }),
        ),
        (
            "BoardDone",
            Request::Board(BoardReq::BoardDone {
                id: "c1".into(),
                receipt: None,
            }),
        ),
        (
            "BoardMove",
            Request::Board(BoardReq::BoardMove {
                source: crate::board::Source::Manual,
                id: "c1".into(),
                column: "done".into(),
            }),
        ),
        (
            "BoardPin",
            Request::Board(BoardReq::BoardPin {
                id: "t".into(),
                kind: None,
                expected: None,
            }),
        ),
        (
            "BoardPut",
            Request::Board(BoardReq::BoardPut {
                id: None,
                title: "card".into(),
                note: String::new(),
                session_id: None,
                column: None,
                work: None,
            }),
        ),
        (
            "BoardResolve",
            Request::Board(BoardReq::BoardResolve {
                identity: "c1".into(),
                updated_at: 1,
            }),
        ),
        (
            "BoardSeen",
            Request::Board(BoardReq::BoardSeen {
                id: "c1".into(),
                completion_seq: 1,
            }),
        ),
        ("BoardSelf", Request::Board(BoardReq::BoardSelf)),
        (
            "BoardSettingsPut",
            Request::Board(BoardReq::BoardSettingsPut {
                revision: "rev-1".into(),
                stale_minutes: 30,
                turn_end_nudge: false,
                done_days: None,
            }),
        ),
        ("BoardSnapshot", Request::Board(BoardReq::BoardSnapshot)),
        (
            "BoardSourceGrant",
            Request::Board(BoardReq::BoardSourceGrant {
                name: "src1".into(),
                level: crate::approval::Level::Read,
                hash: "deadbeef".into(),
            }),
        ),
        (
            "BoardSourceStatus",
            Request::Board(BoardReq::BoardSourceStatus {
                name: "src1".into(),
            }),
        ),
        (
            "BoardTaskPut",
            Request::Board(BoardReq::BoardTaskPut {
                id: "c1".into(),
                group: None,
                reference: None,
                receipt: None,
                waits_on: None,
                attachments: None,
            }),
        ),
        (
            "BoardUndo",
            Request::Board(BoardReq::BoardUndo { id: "c1".into() }),
        ),
        (
            "BotExport",
            Request::BotExport {
                bot: "bot-1".into(),
                out_dir: PathBuf::from("/tmp/nunchiro-bot-out"),
                with_memory: false,
            },
        ),
        ("BotFaceClear", Request::BotFaceClear { id: "bot-1".into() }),
        (
            "BotFaceGet",
            Request::BotFaceGet {
                id: Some("bot-1".into()),
                stage: None,
                sha16: "0123456789abcdef".into(),
            },
        ),
        (
            "BotFacePropose",
            Request::BotFacePropose {
                bot: String::new(),
                file: None,
                accent: Some("blue".into()),
                extra: None,
            },
        ),
        (
            "BotFaceSet",
            Request::BotFaceSet {
                id: "bot-1".into(),
                file: None,
                image_b64: None,
                accent: Some("blue".into()),
                extra: None,
            },
        ),
        (
            "BotFaceUpload",
            Request::BotFaceUpload {
                id: "bot-1".into(),
                upload: "u1".into(),
                offset: 0,
                chunk_b64: String::new(),
                last: true,
                sha256: "0".repeat(64),
            },
        ),
        (
            "BotMemory",
            Request::BotMemory {
                operation: "read".into(),
                text: String::new(),
                topic: None,
                user: false,
                from_user: false,
            },
        ),
        (
            "BotOffer",
            Request::BotOffer {
                name: "helper".into(),
                job: "triage".into(),
                why: "repeated work".into(),
            },
        ),
        (
            "BotTemplateInstall",
            Request::BotTemplateInstall {
                target: Some("starter".into()),
                place: None,
                item: None,
                parts: None,
                confirmed: false,
                import: false,
                review_all: false,
            },
        ),
        ("BotTemplates", Request::BotTemplates),
        (
            "CancelSend",
            Request::Chat(crate::api::ChatReq::CancelSend {
                id: "s1".into(),
                send: "send-1".into(),
            }),
        ),
        (
            "ChatPage",
            Request::Chat(crate::api::ChatReq::ChatPage {
                id: "s1".into(),
                before: None,
                after: None,
                generation: None,
            }),
        ),
        (
            "Close",
            Request::Session(crate::api::SessionReq::Close { id: "s1".into() }),
        ),
        (
            "CloseIdle",
            Request::Session(crate::api::SessionReq::CloseIdle { id: "s1".into() }),
        ),
        (
            "CloseUndo",
            Request::Session(crate::api::SessionReq::CloseUndo { id: "s1".into() }),
        ),
        ("CodexResetLog", Request::CodexResetLog),
        (
            "CodexResetRead",
            Request::CodexResetRead {
                account: "own".into(),
            },
        ),
        (
            "CodexResetUse",
            Request::CodexResetUse {
                account: None,
                reason: "quota".into(),
            },
        ),
        (
            "CommitDraft",
            Request::CommitDraft {
                session: "s1".into(),
            },
        ),
        (
            "ConfigPropose",
            crate::api::ApprovalReq::ConfigPropose {
                proposal: nunchiro_wire::staffing::ConfigProposal::Style {
                    value: nunchiro_wire::staffing::Style::Balanced,
                    why: "Balance plans".into(),
                },
            }
            .into(),
        ),
        (
            "DiffFile",
            Request::Chat(crate::api::ChatReq::DiffFile {
                session: "s1".into(),
                path: "README.md".into(),
                scope: crate::diff::Scope::default(),
            }),
        ),
        (
            "DiffList",
            Request::Chat(crate::api::ChatReq::DiffList {
                session: "s1".into(),
                scope: crate::diff::Scope::default(),
                git: false,
                fresh: false,
            }),
        ),
        (
            "Direct",
            Request::Chat(crate::api::ChatReq::Direct {
                id: "s1".into(),
                on: true,
            }),
        ),
        (
            "DraftPutBack",
            Request::Chat(crate::api::ChatReq::DraftPutBack {
                id: "s1".into(),
                words: "hi".into(),
            }),
        ),
        (
            "DraftTaken",
            Request::Chat(crate::api::ChatReq::DraftTaken {
                id: "s1".into(),
                at: 1,
            }),
        ),
        ("EditorApps", Request::EditorApps),
        (
            "Events",
            Request::Session(crate::api::SessionReq::Events {
                project: None,
                since: None,
            }),
        ),
        ("Exit", Request::Exit),
        ("ExitBlockers", Request::ExitBlockers { holder_floor: 1 }),
        ("ExitIfIdle", Request::ExitIfIdle { holder_floor: 1 }),
        (
            "ExtensionsItemFiles",
            Request::ExtensionsItemFiles { id: "ext-1".into() },
        ),
        (
            "ExtensionsItemRead",
            Request::ExtensionsItemRead {
                id: "ext-1".into(),
                path: "SKILL.md".into(),
            },
        ),
        (
            "ExtensionsItemRemove",
            Request::ExtensionsItemRemove { id: "ext-1".into() },
        ),
        (
            "ExtensionsItemSave",
            Request::ExtensionsItemSave {
                id: "ext-1".into(),
                path: "SKILL.md".into(),
                text: "body".into(),
                base: None,
            },
        ),
        ("ExtensionsList", Request::ExtensionsList),
        (
            "ExtensionsMcpAdd",
            Request::ExtensionsMcpAdd {
                name: "demo".into(),
                command: vec!["/usr/bin/true".into()],
                project: None,
                home_only: false,
            },
        ),
        (
            "ExtensionsMcpRemove",
            Request::ExtensionsMcpRemove {
                name: "demo".into(),
            },
        ),
        (
            "ExtensionsSkillNew",
            Request::ExtensionsSkillNew {
                name: "demo".into(),
                description: "desc".into(),
                hook: false,
            },
        ),
        (
            "FileRead",
            Request::FileRead {
                root: "s1".into(),
                path: "README.md".into(),
            },
        ),
        (
            "FileWrite",
            Request::FileWrite {
                root: "s1".into(),
                path: "README.md".into(),
                text: "hello".into(),
                hash: "deadbeef".into(),
            },
        ),
        (
            "FilesList",
            Request::FilesList {
                root: "s1".into(),
                path: String::new(),
            },
        ),
        (
            "FilesSearch",
            Request::FilesSearch {
                root: "s1".into(),
                query: "hello".into(),
                path: String::new(),
                names: false,
            },
        ),
        ("FirstRun", Request::FirstRun),
        (
            "FolderOffer",
            Request::Session(crate::api::SessionReq::FolderOffer {
                id: "s1".into(),
                text: "check /tmp".into(),
            }),
        ),
        (
            "FolderProbe",
            Request::Machine(crate::api::MachineReq::FolderProbe {
                repos: vec!["github.com/org/repo".into()],
                hints: vec![],
            }),
        ),
        (
            "FolderRemove",
            Request::Session(crate::api::SessionReq::FolderRemove {
                id: "s1".into(),
                folder: proj.clone(),
            }),
        ),
        (
            "ForgetMachine",
            Request::Machine(crate::api::MachineReq::ForgetMachine {
                alias: "peer".into(),
            }),
        ),
        (
            "Forwarded",
            Request::Machine(crate::api::MachineReq::Forwarded {
                caller: sample_remote_caller(),
                request: Box::new(Request::Session(crate::api::SessionReq::List)),
            }),
        ),
        (
            "GitCommit",
            Request::GitCommit {
                session: "s1".into(),
                message: "msg".into(),
                head: String::new(),
                changes: String::new(),
                some: None,
            },
        ),
        (
            "GitProviders",
            Request::GitProviders {
                login: None,
                logout: None,
            },
        ),
        (
            "GitPush",
            Request::GitPush {
                session: "s1".into(),
                shown: sample_shown(),
            },
        ),
        (
            "HandoffPreview",
            Request::Chat(crate::api::ChatReq::HandoffPreview {
                id: "s1".into(),
                through: None,
                last_five: false,
            }),
        ),
        (
            "HandoffSend",
            Request::Chat(crate::api::ChatReq::HandoffSend {
                from: "s1".into(),
                to: AgentKind::Claude,
                text: "continue".into(),
                acp_agent: None,
                model: None,
                effort: None,
            }),
        ),
        ("Health", Request::Machine(crate::api::MachineReq::Health)),
        (
            "Hook",
            Request::Session(crate::api::SessionReq::Hook {
                id: "s1".into(),
                event: "Stop".into(),
                payload: serde_json::json!({}),
            }),
        ),
        (
            "ImagePut",
            Request::Chat(crate::api::ChatReq::ImagePut {
                session: "s1".into(),
                upload: "u1".into(),
                offset: 0,
                chunk_b64: String::new(),
                last: true,
                sha256: "0".repeat(64),
            }),
        ),
        (
            "Label",
            Request::Session(crate::api::SessionReq::Label {
                id: "s1".into(),
                label: "work".into(),
            }),
        ),
        ("Layout", Request::Layout { args: vec![] }),
        (
            "Library",
            crate::api::ApprovalReq::Library {
                action: nunchiro_wire::staffing::LibraryReq::List { project: None },
            }
            .into(),
        ),
        (
            "LibsEntry",
            Request::LibsEntry {
                sha384: "abc".into(),
            },
        ),
        (
            "LibsResolve",
            Request::LibsResolve {
                urls: vec![],
                requester: String::new(),
            },
        ),
        (
            "LimitResume",
            Request::Session(crate::api::SessionReq::LimitResume {
                id: "s1".into(),
                on: true,
            }),
        ),
        ("Links", Request::Machine(crate::api::MachineReq::Links)),
        ("List", Request::Session(crate::api::SessionReq::List)),
        (
            "MacRunNow",
            Request::Session(crate::api::SessionReq::MacRunNow { id: "s1".into() }),
        ),
        (
            "MachineAliases",
            Request::Machine(crate::api::MachineReq::MachineAliases),
        ),
        (
            "MachineDetails",
            Request::Machine(crate::api::MachineReq::MachineDetails { alias: None }),
        ),
        (
            "MachineList",
            Request::Machine(crate::api::MachineReq::MachineList),
        ),
        (
            "MachineMetaSet",
            Request::Machine(crate::api::MachineReq::MachineMetaSet {
                target: crate::machines::meta::MetaTarget::ThisMac,
                role_note: None,
                max_workers: None,
                display_name: None,
            }),
        ),
        (
            "MachinePolicy",
            Request::Machine(crate::api::MachineReq::MachinePolicy {
                action: crate::machines::policy::Action::Unlink {
                    from: None,
                    to: "peer".into(),
                },
            }),
        ),
        (
            "MachineProbe",
            Request::Machine(crate::api::MachineReq::MachineProbe {
                host: "peer.local".into(),
                user: None,
                port: None,
            }),
        ),
        (
            "MachineSet",
            Request::Machine(crate::api::MachineReq::MachineSet {
                alias: "peer".into(),
                access: None,
                projects: None,
            }),
        ),
        (
            "MachineSettings",
            Request::Machine(crate::api::MachineReq::MachineSettings {
                machine: "peer".into(),
                inner: Box::new(Request::AccountList),
            }),
        ),
        (
            "MachineShare",
            Request::Machine(crate::api::MachineReq::MachineShare),
        ),
        (
            "MachineStart",
            Request::Machine(crate::api::MachineReq::MachineStart {
                access: crate::machines::MachineAccess::ApprovalRequired,
                start: Box::new(sample_start_req(AgentKind::Claude)),
            }),
        ),
        (
            "MachineStatus",
            Request::Machine(crate::api::MachineReq::MachineStatus {
                label: None,
                retry: false,
            }),
        ),
        (
            "MachineTrust",
            Request::Machine(crate::api::MachineReq::MachineTrust {
                alias: "peer".into(),
                link: "ssh://peer".into(),
            }),
        ),
        (
            "MemoryWaitCancel",
            Request::Session(crate::api::SessionReq::MemoryWaitCancel { id: "w1".into() }),
        ),
        (
            "MemoryWaitGo",
            Request::Session(crate::api::SessionReq::MemoryWaitGo { id: "w1".into() }),
        ),
        (
            "MemoryWaitList",
            Request::Session(crate::api::SessionReq::MemoryWaitList),
        ),
        (
            "Note",
            Request::Note {
                operation: "list".into(),
                id: None,
                text: None,
                scope: None,
                task: None,
                card: None,
                lesson: None,
                nos: vec![],
            },
        ),
        (
            "OpenInEditor",
            Request::OpenInEditor {
                path: proj.clone(),
                line: None,
                app: None,
            },
        ),
        (
            "OutboxSpend",
            Request::Approval(crate::api::ApprovalReq::OutboxSpend {
                tool: "gmail_send".into(),
                args_hash: "deadbeef".into(),
            }),
        ),
        (
            "OutboxStage",
            Request::Approval(crate::api::ApprovalReq::OutboxStage {
                tool: "gmail_send".into(),
                args: serde_json::json!({}),
                source: None,
            }),
        ),
        (
            "PermissionAnswers",
            Request::Permission(crate::api::PermissionReq::PermissionAnswers {
                project: proj.clone(),
                on: false,
            }),
        ),
        (
            "PlaceExplain",
            Request::Machine(crate::api::MachineReq::PlaceExplain {
                project: proj.clone(),
                machine: None,
                needs: vec![],
                mode: None,
                kind: None,
                continues: None,
                class: None,
            }),
        ),
        (
            "PlaceStart",
            Request::Machine(crate::api::MachineReq::PlaceStart {
                machine: Some("local".into()),
                needs: vec![],
                start: Box::new(sample_start_req(AgentKind::Claude)),
            }),
        ),
        (
            "Plugin",
            Request::Plugin {
                action: crate::plugins::Action::List,
            },
        ),
        (
            "PrBranch",
            Request::PrBranch {
                path: "/tmp/wt".into(),
            },
        ),
        ("PrChip", Request::PrChip { id: "s1".into() }),
        (
            "PrCreate",
            Request::PrCreate {
                session: "s1".into(),
                shown: sample_shown(),
                title: "title".into(),
                body: "body".into(),
                base: "main".into(),
                draft: false,
            },
        ),
        (
            "PrDraft",
            Request::PrDraft {
                session: "s1".into(),
            },
        ),
        ("PrFront", Request::PrFront { front: true }),
        ("PrList", Request::PrList { issues: false }),
        ("PrLive", Request::PrLive { url: None }),
        (
            "PrLiveSet",
            Request::PrLiveSet {
                on: Some(true),
                offered: None,
            },
        ),
        (
            "PrMerge",
            Request::PrMerge {
                url: "https://example.test/org/repo/pull/1".into(),
                method: "squash".into(),
                head: String::new(),
            },
        ),
        (
            "PrView",
            Request::PrView {
                url: "https://example.test/org/repo/pull/1".into(),
            },
        ),
        (
            "PrWatch",
            Request::PrWatch {
                url: "https://example.test/org/repo/pull/1".into(),
                on: true,
            },
        ),
        (
            "PrWrite",
            Request::PrWrite {
                session: "s1".into(),
                commit: false,
                files: vec![],
            },
        ),
        (
            "PrWriteCancel",
            Request::PrWriteCancel {
                session: "s1".into(),
            },
        ),
        (
            "ProblemFix",
            Request::ProblemFix {
                id: "s1".into(),
                fix: crate::problems::Fix::Restart,
            },
        ),
        (
            "ProjectClone",
            Request::ProjectClone {
                url: "https://example.test/org/repo.git".into(),
                parent: "/tmp".into(),
            },
        ),
        (
            "ProjectCloneCancel",
            Request::ProjectCloneCancel { job: "j1".into() },
        ),
        (
            "ProjectCloneState",
            Request::ProjectCloneState { job: "j1".into() },
        ),
        (
            "ProjectCreate",
            Request::ProjectCreate {
                name: "demo".into(),
                parent: Some("/tmp".into()),
            },
        ),
        ("ProjectFolders", Request::ProjectFolders),
        (
            "ProjectIconGet",
            Request::ProjectIconGet {
                project: proj.clone(),
            },
        ),
        (
            "ProjectIconSet",
            Request::ProjectIconSet {
                project: proj.clone(),
                data_b64: String::new(),
            },
        ),
        (
            "ProjectLocate",
            Request::ProjectLocate {
                from: "/tmp/a".into(),
                to: "/tmp/b".into(),
            },
        ),
        (
            "QueueConnect",
            Request::Approval(crate::api::ApprovalReq::QueueConnect),
        ),
        (
            "QuitSettings",
            Request::QuitSettings {
                patch: LifetimePatch::default(),
            },
        ),
        (
            "Read",
            Request::Session(crate::api::SessionReq::Read {
                id: "s1".into(),
                after: 0,
            }),
        ),
        (
            "ReceiptUndo",
            Request::ReceiptUndo {
                id: "rcpt-1".into(),
            },
        ),
        (
            "Remote",
            Request::Machine(crate::api::MachineReq::Remote {
                machine: "peer".into(),
                user: None,
                request: Box::new(Request::Session(crate::api::SessionReq::List)),
            }),
        ),
        (
            "RemoteService",
            Request::Machine(crate::api::MachineReq::RemoteService { restart: false }),
        ),
        (
            "Resize",
            Request::Session(crate::api::SessionReq::Resize {
                id: "s1".into(),
                cols: 80,
                rows: 24,
            }),
        ),
        (
            "Role",
            Request::Role {
                operation: "list".into(),
                role: None,
                name: None,
                why: None,
            },
        ),
        (
            "RoleSkillsSeen",
            crate::api::MachineReq::RoleSkillsSeen.into(),
        ),
        (
            "RoomAnswer",
            Request::RoomAnswer {
                ask: "a1".into(),
                give_up: false,
                project: None,
            },
        ),
        ("RoomCheck", Request::RoomCheck { project: None }),
        (
            "RoomPin",
            Request::RoomPin {
                project: None,
                message: "m1".into(),
                pinned: true,
            },
        ),
        (
            "RoomRead",
            Request::RoomRead {
                project: None,
                since: None,
                log: None,
            },
        ),
        (
            "RoomReply",
            Request::RoomReply {
                message: "m1".into(),
                body: "ack".into(),
                project: None,
            },
        ),
        (
            "RoomSend",
            Request::RoomSend {
                to: None,
                thread: None,
                task: None,
                body: "hello".into(),
                ask: false,
                project: None,
            },
        ),
        (
            "RoomThread",
            Request::RoomThread {
                thread: "t1".into(),
                project: None,
            },
        ),
        (
            "Routine",
            Request::Routine {
                action: crate::schedule::routine::Action::List,
            },
        ),
        (
            "ScheduleAdd",
            Request::Schedule(ScheduleReq::ScheduleAdd {
                run: sample_schedule_run(),
                at: "09:00".into(),
                daily: true,
                replace: None,
                days: vec![],
            }),
        ),
        (
            "ScheduleChange",
            Request::Schedule(ScheduleReq::ScheduleChange {
                id: "sch-1".into(),
                change: "pause".into(),
            }),
        ),
        ("ScheduleList", Request::Schedule(ScheduleReq::ScheduleList)),
        (
            "SchedulePause",
            Request::Schedule(ScheduleReq::SchedulePause {
                id: "sch-1".into(),
                paused: true,
            }),
        ),
        (
            "SchedulePrecheck",
            Request::Schedule(ScheduleReq::SchedulePrecheck {
                id: "sch-1".into(),
                command: String::new(),
            }),
        ),
        (
            "SchedulePropose",
            Request::Schedule(ScheduleReq::SchedulePropose {
                who: "bot".into(),
                when: "daily 09:00".into(),
                task: "check".into(),
                level: None,
            }),
        ),
        (
            "ScheduleRemove",
            Request::Schedule(ScheduleReq::ScheduleRemove { id: "sch-1".into() }),
        ),
        (
            "ScheduleRunNow",
            Request::Schedule(ScheduleReq::ScheduleRunNow { id: "sch-1".into() }),
        ),
        (
            "SendAttach",
            Request::Chat(crate::api::ChatReq::SendAttach {
                id: "s1".into(),
                send: "send-1".into(),
            }),
        ),
        (
            "SendDetach",
            Request::Chat(crate::api::ChatReq::SendDetach {
                id: "s1".into(),
                send: "send-1".into(),
            }),
        ),
        (
            "SendKeys",
            Request::Chat(crate::api::ChatReq::SendKeys {
                id: "s1".into(),
                keys: vec!["enter".into()],
                seen: vec![],
                composer: false,
            }),
        ),
        (
            "SendLater",
            Request::Chat(crate::api::ChatReq::SendLater {
                id: "s1".into(),
                send: "send-1".into(),
            }),
        ),
        (
            "SendNow",
            Request::Chat(crate::api::ChatReq::SendNow {
                id: "s1".into(),
                send: "send-1".into(),
            }),
        ),
        (
            "SendText",
            Request::Chat(crate::api::ChatReq::SendText {
                id: "s1".into(),
                text: "hello".into(),
                seen: vec![],
                composer: false,
                unheard: false,
            }),
        ),
        (
            "SessionContext",
            Request::Chat(crate::api::ChatReq::SessionContext {
                id: "s1".into(),
                refresh: false,
            }),
        ),
        (
            "SessionTidy",
            Request::Session(crate::api::SessionReq::SessionTidy {
                id: "s1".into(),
                why: "done".into(),
            }),
        ),
        (
            "SetMode",
            Request::Permission(crate::api::PermissionReq::SetMode {
                id: "s1".into(),
                mode: "manual".into(),
            }),
        ),
        (
            "SetupGrant",
            Request::Approval(crate::api::ApprovalReq::SetupGrant {
                path: proj.clone(),
                hash: "deadbeef".into(),
            }),
        ),
        (
            "SetupStatus",
            Request::Approval(crate::api::ApprovalReq::SetupStatus { path: proj.clone() }),
        ),
        (
            "SkillPropose",
            Request::SkillPropose {
                name: "demo".into(),
                content: "---\nname: demo\ndescription: demo\n---\n".into(),
                item: None,
            },
        ),
        (
            "SkillUndo",
            Request::SkillUndo {
                name: "demo".into(),
            },
        ),
        (
            "Snapshot",
            Request::Session(crate::api::SessionReq::Snapshot),
        ),
        ("Start", sample_start_req(AgentKind::Claude)),
        (
            "StartAnyway",
            Request::Session(crate::api::SessionReq::StartAnyway {
                start: Box::new(sample_start_req(AgentKind::Claude)),
            }),
        ),
        (
            "StartOrWait",
            Request::Session(crate::api::SessionReq::StartOrWait {
                start: Box::new(sample_start_req(AgentKind::Claude)),
            }),
        ),
        (
            "SteerNow",
            Request::Chat(crate::api::ChatReq::SteerNow {
                id: "s1".into(),
                text: "steer".into(),
                seen: vec![],
            }),
        ),
        ("Stop", Request::Stop),
        (
            "StoreCopyPut",
            crate::api::MachineReq::StoreCopyPut {
                source: "m1".into(),
                step: crate::database::receive::CopyStep::Finish,
            }
            .into(),
        ),
        (
            "Subagents",
            Request::Chat(crate::api::ChatReq::Subagents {
                id: "s1".into(),
                open: None,
            }),
        ),
        (
            "SwitchModel",
            Request::Session(crate::api::SessionReq::SwitchModel {
                id: "s1".into(),
                model: None,
                effort: None,
                fast: None,
                ultracode: None,
            }),
        ),
        (
            "TakeBack",
            Request::Chat(crate::api::ChatReq::TakeBack { id: "s1".into() }),
        ),
        (
            "Task",
            Request::Task {
                operation: "list".into(),
                id: None,
                text: String::new(),
                accept: vec![],
                project: None,
                path: None,
                session: None,
                cites: None,
                all: false,
                level: None,
                who: None,
                due: None,
                effort: None,
                package: None,
                why: None,
                explain: None,
                account: None,
                after: vec![],
                item: None,
            },
        ),
        (
            "TeamOpen",
            Request::TeamOpen {
                name: "worker".into(),
                level: None,
            },
        ),
        (
            "TokenCreate",
            Request::Token(crate::api::TokenReq::TokenCreate {
                scope: crate::tokens::Scope::Read,
                project: None,
                expires_in_ms: None,
            }),
        ),
        ("TokenList", Request::Token(crate::api::TokenReq::TokenList)),
        (
            "TokenRevoke",
            Request::Token(crate::api::TokenReq::TokenRevoke { id: "tok-1".into() }),
        ),
        (
            "TreeEdit",
            Request::Tree(TreeReq::TreeEdit {
                edit: crate::tree::TreeEdit::GroupCreate {
                    name: "g1".into(),
                    project: "/tmp/p".into(),
                },
            }),
        ),
        ("TreeGet", Request::Tree(TreeReq::TreeGet)),
        (
            "Trigger",
            Request::Trigger {
                action: crate::schedule::triggers::Action::List,
            },
        ),
        (
            "TriggerPropose",
            Request::TriggerPropose {
                name: "ci".into(),
                on: crate::schedule::triggers::Source::Cli,
                github: None,
                kind: AgentKind::Claude,
                task: "run".into(),
            },
        ),
        (
            "Typing",
            Request::Chat(crate::api::ChatReq::Typing { id: "s1".into() }),
        ),
        (
            "UsageDetail",
            Request::UsageDetail {
                days: 7,
                account: None,
                sessions: None,
            },
        ),
        (
            "UserCommands",
            Request::UserCommands {
                kind: AgentKind::Claude,
            },
        ),
        (
            "WidgetAct",
            Request::Widget(WidgetReq::WidgetAct {
                name: "w1".into(),
                session: None,
                row: Some(0),
                ran_at_ms: Some(1),
                text: None,
                target: None,
                hash: None,
                frame: None,
            }),
        ),
        ("WidgetList", Request::Widget(WidgetReq::WidgetList)),
        (
            "WidgetPage",
            Request::Widget(WidgetReq::WidgetPage { name: "w1".into() }),
        ),
        (
            "WidgetPageData",
            Request::Widget(WidgetReq::WidgetPageData {
                name: "w1".into(),
                hash: "deadbeef".into(),
            }),
        ),
        (
            "WidgetRun",
            Request::Widget(WidgetReq::WidgetRun {
                name: "w1".into(),
                session: None,
            }),
        ),
        (
            "WindowAnswer",
            Request::Approval(crate::api::ApprovalReq::WindowAnswer {
                item: "item-1".into(),
                answer: crate::queue::Answer::AllowOnce,
                confirmed: true,
            }),
        ),
        ("WindowAuth", Request::WindowAuth),
        (
            "Worktree",
            Request::Worktree {
                operation: "list".into(),
                project: Some(proj),
                path: None,
                branch: None,
                base: String::new(),
                label: String::new(),
                from: None,
                confirm: None,
            },
        ),
    ]
}

/// Payload-sensitive and nested-envelope sub-cases whose access classification differs
/// from the canonical default instance of the same variant.
pub(super) fn dynamic_corpus() -> Vec<(&'static str, Request)> {
    let proj = PathBuf::from("/tmp/nunchiro-corpus-project");
    vec![
        (
            "AgentList[mine=true]",
            Request::Session(crate::api::SessionReq::AgentList { mine: true }),
        ),
        (
            "BotExport[with_memory=true]",
            Request::BotExport {
                bot: "bot-1".into(),
                out_dir: PathBuf::from("/tmp/nunchiro-bot-out"),
                with_memory: true,
            },
        ),
        (
            "BotFaceGet[id+stage]",
            Request::BotFaceGet {
                id: Some("bot-1".into()),
                stage: Some("stg-1".into()),
                sha16: "0123456789abcdef".into(),
            },
        ),
        (
            "BotFaceGet[stage]",
            Request::BotFaceGet {
                id: None,
                stage: Some("stg-1".into()),
                sha16: "0123456789abcdef".into(),
            },
        ),
        (
            "BotTemplateInstall[apply_item]",
            Request::BotTemplateInstall {
                target: None,
                place: None,
                item: Some("item-1".into()),
                parts: None,
                confirmed: false,
                import: false,
                review_all: false,
            },
        ),
        (
            "BotTemplateInstall[confirmed]",
            Request::BotTemplateInstall {
                target: None,
                place: None,
                item: None,
                parts: None,
                confirmed: true,
                import: false,
                review_all: false,
            },
        ),
        (
            "BotTemplateInstall[review_all]",
            Request::BotTemplateInstall {
                target: None,
                place: None,
                item: None,
                parts: None,
                confirmed: false,
                import: false,
                review_all: true,
            },
        ),
        (
            "CodexResetUse[explicit_account]",
            Request::CodexResetUse {
                account: Some("own".into()),
                reason: "quota".into(),
            },
        ),
        (
            "FileRead[root=data]",
            Request::FileRead {
                root: "data".into(),
                path: "notes.md".into(),
            },
        ),
        (
            "FileWrite[root=data]",
            Request::FileWrite {
                root: "data".into(),
                path: "notes.md".into(),
                text: "x".into(),
                hash: "deadbeef".into(),
            },
        ),
        (
            "FileWrite[touches_nunchiro]",
            Request::FileWrite {
                root: "s1".into(),
                path: ".nunchiro/config.json".into(),
                text: "x".into(),
                hash: "deadbeef".into(),
            },
        ),
        (
            "FilesList[root=data]",
            Request::FilesList {
                root: "data".into(),
                path: String::new(),
            },
        ),
        (
            "FilesSearch[root=data]",
            Request::FilesSearch {
                root: "data".into(),
                query: "secret".into(),
                path: String::new(),
                names: false,
            },
        ),
        (
            "Forwarded[Start]",
            Request::Machine(crate::api::MachineReq::Forwarded {
                caller: sample_remote_caller(),
                request: Box::new(sample_start_req(AgentKind::Claude)),
            }),
        ),
        (
            "Forwarded[TokenCreate]",
            Request::Machine(crate::api::MachineReq::Forwarded {
                caller: sample_remote_caller(),
                request: Box::new(Request::Token(crate::api::TokenReq::TokenCreate {
                    scope: crate::tokens::Scope::Read,
                    project: None,
                    expires_in_ms: None,
                })),
            }),
        ),
        (
            "MachinePolicy[Propose]",
            Request::Machine(crate::api::MachineReq::MachinePolicy {
                action: crate::machines::policy::Action::Propose {
                    target: crate::machines::meta::MetaTarget::ThisMac,
                    patch: crate::machines::policy::PolicyPatch::default(),
                    reason: "load".into(),
                },
            }),
        ),
        (
            "PermissionAnswers[on=true]",
            Request::Permission(crate::api::PermissionReq::PermissionAnswers {
                project: proj.clone(),
                on: true,
            }),
        ),
        (
            "QuitSettings[asks_leads_any]",
            Request::QuitSettings {
                patch: sample_leads_any_patch(),
            },
        ),
        (
            "Routine[Clear]",
            Request::Routine {
                action: crate::schedule::routine::Action::Clear {
                    entry_id: "e1".into(),
                },
            },
        ),
        (
            "Routine[Status]",
            Request::Routine {
                action: crate::schedule::routine::Action::Status {
                    entry_id: "e1".into(),
                },
            },
        ),
        (
            "SendText[lone_esc]",
            Request::Chat(crate::api::ChatReq::SendText {
                id: "s1".into(),
                text: "\x1b".into(),
                seen: vec![],
                composer: false,
                unheard: false,
            }),
        ),
        (
            "SendText[shift_tab_esc]",
            Request::Chat(crate::api::ChatReq::SendText {
                id: "s1".into(),
                text: "\x1b[Z".into(),
                seen: vec![],
                composer: false,
                unheard: false,
            }),
        ),
        (
            "SessionContext[refresh=true]",
            Request::Chat(crate::api::ChatReq::SessionContext {
                id: "s1".into(),
                refresh: true,
            }),
        ),
        (
            "Worktree[branches]",
            Request::Worktree {
                operation: "branches".into(),
                project: Some(proj.clone()),
                path: None,
                branch: None,
                base: String::new(),
                label: String::new(),
                from: None,
                confirm: None,
            },
        ),
        (
            "Worktree[open]",
            Request::Worktree {
                operation: "open".into(),
                project: Some(proj),
                path: Some(PathBuf::from("/tmp/wt")),
                branch: None,
                base: String::new(),
                label: String::new(),
                from: None,
                confirm: None,
            },
        ),
    ]
}

fn render_snapshot() -> String {
    let mut out = String::new();
    out.push_str("# Live access table snapshot (generated by access::corpus_tests; ADR 0002).\n");
    out.push_str("# Do not hand-edit. Regenerate with: NUNCHIRO_UPDATE_ACCESS_SNAPSHOT=1 cargo test -p nunchiro-core access_snapshot_is_current\n");
    out.push_str("#\n");
    out.push_str("# Canonical variants (sorted, 100% exhaustive):\n");
    for (label, req) in canonical_corpus() {
        out.push_str(&access_row(&req).format_snapshot(label));
        out.push('\n');
    }
    out.push_str("#\n");
    out.push_str("# Dynamic / payload-sensitive sub-cases (sorted):\n");
    for (label, req) in dynamic_corpus() {
        out.push_str(&access_row(&req).format_snapshot(label));
        out.push('\n');
    }
    out
}

#[test]
fn corpus_covers_every_request_variant_exhaustively_and_round_trips_json() {
    let corpus = canonical_corpus();
    let mut seen = BTreeSet::new();
    let mut prev: Option<&str> = None;

    for (label, req) in &corpus {
        let actual_name = variant_name(req);
        assert_eq!(
            *label, actual_name,
            "corpus label {label} does not match Request variant {actual_name}"
        );
        if let Some(p) = prev {
            assert!(
                p < *label,
                "canonical_corpus must be strictly sorted: {p} came before {label}"
            );
        }
        prev = Some(label);
        assert!(
            seen.insert(actual_name),
            "duplicate Request variant in canonical_corpus: {actual_name}"
        );

        // Verify JSON wire serialization carries a non-empty `op` tag and round-trips cleanly.
        let val = serde_json::to_value(req)
            .unwrap_or_else(|e| panic!("failed to serialize {label}: {e}"));
        let op = val
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or_else(|| panic!("missing op tag on {label}: {val}"));
        assert!(!op.is_empty(), "empty op tag on {label}");
        let back: Request = serde_json::from_value(val.clone())
            .unwrap_or_else(|e| panic!("failed to deserialize {label} ({val}): {e}"));
        assert_eq!(variant_name(&back), actual_name);
    }

    // Soundness proof of full Request coverage:
    // 1. `access_row` and `variant_name` match every `Request` variant exhaustively with no `_`
    //    wildcard arm, so adding a variant fails to compile until classified.
    // 2. The loop above verifies every `canonical_corpus` entry maps to a unique `variant_name`.
    // 3. `seen.len()` must match both the generated JSON Schema `Request.oneOf` count and the
    //    pinned wire operation count so no variant can silently slip out of corpus and schema.
    let schema: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/api/nunchiro-api.schema.json"
    )))
    .expect("valid api schema");
    let schema_variants = schema["$defs"]["Request"]["oneOf"]
        .as_array()
        .expect("Request oneOf array")
        .len();
    assert_eq!(
        seen.len(),
        schema_variants,
        "corpus variant count ({}) must equal schema Request.oneOf count ({schema_variants})",
        seen.len()
    );
    assert_eq!(seen.len(), 237, "expected 237 wire operations");

    // Verify dynamic sub-cases are sorted and round-trip cleanly too.
    let mut prev_dyn: Option<&str> = None;
    for (label, req) in dynamic_corpus() {
        if let Some(p) = prev_dyn {
            assert!(
                p < label,
                "dynamic_corpus must be strictly sorted: {p} came before {label}"
            );
        }
        prev_dyn = Some(label);
        let val = serde_json::to_value(&req)
            .unwrap_or_else(|e| panic!("failed to serialize dynamic {label}: {e}"));
        let back: Request = serde_json::from_value(val)
            .unwrap_or_else(|e| panic!("failed to deserialize dynamic {label}: {e}"));
        assert_eq!(variant_name(&back), variant_name(&req));
    }
}

#[test]
fn human_only_scaffold_is_strict_default_deny() {
    assert_eq!(HUMAN_ONLY.owner, OwnerAccess::Any);
    assert_eq!(HUMAN_ONLY.agent_session, AgentAccess::Deny);
    assert_eq!(HUMAN_ONLY.token_session, TokenAccess::Never);
    assert_eq!(HUMAN_ONLY.home_locked, HomeLockedAccess::Deny);
    assert_eq!(HUMAN_ONLY.paired_browser, BrowserAccess::Deny);
    assert_eq!(HUMAN_ONLY.peer_machine, PeerAccess::LocalOnly);
    assert_eq!(HUMAN_ONLY.route, RouteKind::LocalOnly);
    assert_eq!(HUMAN_ONLY.nested_check, NestedCheck::None);
}

#[test]
fn access_snapshot_is_current() {
    let rendered = render_snapshot();
    let path = std::path::Path::new(SNAPSHOT_FILE);
    if std::env::var_os("NUNCHIRO_UPDATE_ACCESS_SNAPSHOT").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create docs/api/access");
        }
        std::fs::write(path, &rendered).expect("write access snapshot");
        return;
    }
    let committed = std::fs::read_to_string(path).unwrap_or_else(|e| {
        panic!(
            "missing {}: {e}. Run NUNCHIRO_UPDATE_ACCESS_SNAPSHOT=1 cargo test -p nunchiro-core access_snapshot_is_current",
            path.display()
        )
    });
    assert_eq!(
        committed, rendered,
        "docs/api/access/requests.snap is out of date; regenerate with NUNCHIRO_UPDATE_ACCESS_SNAPSHOT=1"
    );
}

#[test]
fn model_intel_library_and_proposal_variants_round_trip_and_keep_owner_access() {
    use nunchiro_wire::staffing::{ConfigProposal, LibraryReq};
    for action in [
        LibraryReq::ModelIntel,
        LibraryReq::ModelScout {
            model: "acme/model-x".into(),
            refresh: false,
        },
        LibraryReq::ModelIgnore {
            model: "acme/model-x".into(),
        },
        LibraryReq::ModelOutcome {
            model: "acme/model-x".into(),
            cohort: "writing".into(),
            level: "standard".into(),
            outcome: "kept".into(),
            kept_pct: None,
        },
    ] {
        let req: Request = crate::api::ApprovalReq::Library { action }.into();
        let row = access_row(&req);
        assert_eq!(row.owner, OwnerAccess::WindowOnly);
        assert_eq!(row.agent_session, AgentAccess::Deny);
        assert_eq!(row.token_session, TokenAccess::Never);
        let back: Request = serde_json::from_value(serde_json::to_value(&req).unwrap()).unwrap();
        assert_eq!(variant_name(&back), "Library");
    }
    let adopt_req: Request = crate::api::ApprovalReq::ConfigPropose {
        proposal: ConfigProposal::ModelAdopt {
            role: "Builder".into(),
            harness: "openrouter".into(),
            model: "acme/model-x".into(),
            why: "Adopt new model".into(),
        },
    }
    .into();
    let row = access_row(&adopt_req);
    assert_eq!(row.owner, OwnerAccess::Any);
    let back: Request = serde_json::from_value(serde_json::to_value(&adopt_req).unwrap()).unwrap();
    assert_eq!(variant_name(&back), "ConfigPropose");
}
