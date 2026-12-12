//! Security-core `Read only` link enforcement: exhaustive `is_read(request)` classification
//! (no wildcard arm so every new `Request` variant must be classified at compile time) and the
//! common remote send choke point check covering all four send paths.
use super::policy;
use crate::api::{RefusalCode, Request};
use std::path::Path;

/// Exhaustive read classification for `Read only` links.
/// Only `Health`, `Links`, `List`, `Snapshot`, `FolderProbe`, and session reads are allowed.
/// Every other `Request` variant is refused with `read_only_link`.
#[rustfmt::skip]
pub fn is_read(request: &Request) -> bool {
    use Request::*;
    match request {
        Health | Links | List | Snapshot | FolderProbe { .. }
        | Read { .. } | AgentRead { .. } | AgentGet { .. } | AgentList { .. } => true,
        Forwarded { request, .. } => is_read(request),
        DiffList { .. } | DiffFile { .. }
        | FilesList { .. } | FileRead { .. } | FilesSearch { .. }
        | RemoteService { .. } | Remote { .. } | AddMachine { .. } | ForgetMachine { .. }
        | MachineSet { .. } | MachineList | MachineMetaSet { .. } | MachinePolicy { .. }
        | PlaceExplain { .. } | PlaceStart { .. }
        | MachineStart { .. } | MachineSettings { .. } | Admit { .. }
        | MachineDetails { .. } | MachineAliases | MachineProbe { .. }
        | MachineShare | MachineTrust { .. } | MachineStatus { .. }
        | ChatPage { .. } | HandoffPreview { .. } | HandoffSend { .. }
        | PrChip { .. } | Subagents { .. } | PrLive { .. } | PrLiveSet { .. }
        | PrWatch { .. } | PrFront { .. } | PrView { .. } | PrList { .. }
        | PrMerge { .. } | PrBranch { .. } | GitPush { .. } | PrDraft { .. }
        | PrWrite { .. } | PrWriteCancel { .. } | CommitDraft { .. } | GitCommit { .. }
        | PrCreate { .. } | LibsResolve { .. } | LibsEntry { .. }
        | TokenCreate { .. } | TokenList | TokenRevoke { .. }
        | AccountList | AccountCheck { .. } | AccountAdd { .. } | AccountRename { .. }
        | AccountUsage { .. } | CodexResetRead { .. } | CodexResetUse { .. } | CodexResetLog
        | UsageDetail { .. } | SessionContext { .. } | UserCommands { .. }
        | AccountRemove { .. } | AccountSignIn { .. } | AccountSignInCode { .. }
        | AccountSignInCancel { .. } | AccountSignInState { .. }
        | AgentUpdateStart { .. } | AgentUpdateCancel { .. } | AgentUpdateState
        | AgentModels | FirstRun | ProblemFix { .. } | Worktree { .. }
        | AgentSend { .. } | AgentPrompt { .. } | FolderOffer { .. } | FolderRemove { .. }
        | SteerNow { .. } | AgentKeys { .. } | AgentFailover { .. } | Events { .. }
        | CancelSend { .. } | BoardSnapshot | BoardSeen { .. } | BoardPut { .. }
        | BoardDelete { .. } | BoardMove { .. } | BoardResolve { .. }
        | BoardColumnsPut { .. } | BoardSettingsPut { .. } | BoardTaskPut { .. }
        | BoardUndo { .. } | BoardDone { .. } | BoardAdd { .. } | BoardSelf
        | TreeGet | TreeEdit { .. } | Start { .. } | StartAnyway { .. } | StartOrWait { .. }
        | MemoryWaitList | MemoryWaitGo { .. } | MemoryWaitCancel { .. } | MacRunNow { .. }
        | SendText { .. } | SendKeys { .. } | Resize { .. } | Close { .. } | CloseIdle { .. }
        | SessionTidy { .. } | CloseUndo { .. } | Label { .. } | Hook { .. }
        | QueueConnect | Answer { .. } | WindowAnswer { .. }
        | Stop | Exit | ExitIfIdle { .. } | ExitBlockers { .. } | WindowAuth
        | BoardSourceStatus { .. } | BoardSourceGrant { .. } | BoardSourceMove { .. }
        | FileWrite { .. } | AcpAgentStatus { .. } | AcpAgentGrant { .. } | AcpAgents
        | AcpAgentCheck { .. } | AcpAgentAdd { .. } | AcpAgentLogin { .. }
        | AcpAgentSignIn { .. } | AcpAgentSignInState { .. } | AcpAgentSignInCancel { .. }
        | AcpAgentSignOut { .. } | AcpAgentTry { .. }
        | ExtensionsList | ExtensionsMcpAdd { .. } | ExtensionsMcpRemove { .. }
        | ExtensionsItemFiles { .. } | ExtensionsItemRead { .. } | ExtensionsItemSave { .. }
        | ExtensionsSkillNew { .. } | ExtensionsItemRemove { .. }
        | ApprovalStatus { .. } | ApprovalGrant { .. } | SetupStatus { .. } | SetupGrant { .. }
        | QuitSettings { .. } | GitProviders { .. } | PermissionAnswers { .. }
        | Layout { .. } | WidgetList | WidgetRun { .. } | WidgetAct { .. }
        | WidgetPage { .. } | WidgetPageData { .. } | Plugin { .. } | Trigger { .. }
        | SwitchModel { .. } | SetMode { .. } | AgentPermissionGet | AgentPermissionSet { .. }
        | AgentCommandStatus { .. } | AgentCommandCheck { .. } | AgentCommandGrant { .. }
        | AgentCommandReset { .. } | ImagePut { .. } | Browser { .. } | BrowserTaken { .. }
        | StepShot { .. } | BrowserNext | BrowserDone { .. }
        | ProjectCreate { .. } | ProjectClone { .. } | ProjectCloneState { .. }
        | ProjectCloneCancel { .. } | OpenInEditor { .. } | EditorApps
        | ProjectIconSet { .. } | ProjectIconGet { .. } | ProjectFolders | ProjectLocate { .. }
        | ScheduleList | ScheduleAdd { .. } | ScheduleRemove { .. } | ScheduleRunNow { .. }
        | SchedulePause { .. } | SchedulePrecheck { .. } | Routine { .. }
        | SchedulePropose { .. } | TriggerPropose { .. } | SkillPropose { .. } | SkillUndo { .. }
        | BotOffer { .. } | BotFaceSet { .. } | BotFaceClear { .. } | BotFaceUpload { .. }
        | BotFaceGet { .. } | BotFacePropose { .. } | BotTemplates | BotTemplateInstall { .. }
        | BotExport { .. } | PageList | PageGet { .. } | PagePut { .. } | PageAsk { .. }
        | BotMemory { .. } | ScheduleChange { .. } | OutboxStage { .. } | OutboxSpend { .. }
        | LimitResume { .. } | Typing { .. } | SendNow { .. } | SendLater { .. }
        | SendAttach { .. } | SendDetach { .. } | DraftTaken { .. } | DraftPutBack { .. }
        | TakeBack { .. } | Direct { .. } | TeamOpen { .. } | Task { .. } | Role { .. }
        | Note { .. } | RoomSend { .. } | RoomReply { .. } | RoomCheck { .. }
        | RoomThread { .. } | RoomRead { .. } | RoomPin { .. } | RoomAnswer { .. } => false,
    }
}

pub fn read_only_refusal(alias: &str) -> String {
    RefusalCode::ReadOnlyLink.format(&format!(
        "The link to {alias} is Read only. Change it with `nunchiro machines link {alias} --access manual` or in Settings > Machines."
    ))
}

/// Common remote send choke point: fails closed if `machine-meta.v2.json` is corrupt/symlink,
/// and refuses every non-read `Request` when `alias` is linked as `Read only`.
pub fn check_read_only_send(home: &Path, alias: &str, request: &Request) -> Result<(), String> {
    if is_read(request) {
        return Ok(());
    }
    if policy::is_read_only(home, alias)? {
        return Err(read_only_refusal(alias));
    }
    Ok(())
}

/// Return true if `request` is a non-read mutation that must be blocked while a link is
/// in the `Updating access` transition state (starts, steers, prompts, settings writes, etc.).
pub fn blocks_during_access_update(request: &Request) -> bool {
    !is_read(request)
}

pub fn updating_access_refusal(alias: &str) -> String {
    format!("machine {alias} is updating access; wait for in-flight requests to finish")
}
