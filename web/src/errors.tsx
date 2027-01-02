// Tickets 312, 476: an error in plain words (what happened, what to do) from the catalogue; the core's or the OS's own
// text shows only under a closed Details line. The known-failures-to-sentences idea is Orca's
// (src/renderer/src/components/settings/accounts-pane-action-errors.ts, MIT License, Copyright (c) 2026 Lovecast Inc.;
// idea only, no code taken).
import { useEffect, useState } from 'react';
import { CoreRefusal, type KnownRefusalCode } from './api';
import { makeT, type Key, type Language } from './i18n';
import { GROUP_ROWS } from './errors-groups';
import { copyText } from './terminal/clipboard';

type T = (key: Key, args?: Record<string, string | number>) => string;

/** pressure.rs HELD*: a new seat held while the Mac is low on memory. */
const LOW_MEMORY = /^(Your|This) Mac is low on memory, so the new session was not started/;
/** Whether a start was refused by the low-memory hold, which the owner's "Start anyway" passes. */
export const isLowMemory = (e: unknown) =>
  !(e instanceof CoreRefusal && (e.hasExplicitRefusal || e.wireCode !== null)) && LOW_MEMORY.test(rawError(e));
/** plugins.rs STOPPED_START: the owner's start a plugin's check refused ("Quiet hours stopped this start: ..."). */
const STOPPED = / stopped this start: /;
/** A start the owner's Start anyway passes: a low-memory hold or a plugin's check. */
export const isHeld = (e: unknown) =>
  !(e instanceof CoreRefusal && (e.hasExplicitRefusal || e.wireCode !== null)) && (isLowMemory(e) || STOPPED.test(rawError(e)));
/** A window start as sent: `anyway` wraps it as the owner's Start anyway, past a low-memory hold; `wait` as a start that,
 *  when held, waits for memory and starts by itself (its reply is `memory_waiting`, the status bar lists it). */
export const startOp = (start: { op: 'start'; [k: string]: unknown }, anyway = false, wait = false) =>
  anyway ? { op: 'start_anyway', start } : wait ? { op: 'start_or_wait', start } : start;
export const startSessionOp = (session: Record<string, unknown>, anyway = false, wait = false) =>
  startOp({ op: 'start', session }, anyway, wait);

// [pattern, what happened, what to do]. The web gets only the core's message string (no code), so patterns are the
// core's own wording. Order matters: the first match wins. A named group (`(?<name>...)`) fills that placeholder.
export const UNSAVED_HANDS_STOP = /^(?:hands_app_denied: )?hands_stopped: not saved: /;

export const KNOWN: [RegExp, Key, Key?][] = [
  [/^project-notes\.json: /, 'pnotes.err.state'],
  [/^could not save project-notes\.json /, 'pnotes.err.restore'],
  [/^could not save project-notes\.json: /, 'pnotes.err.save'],
  // git_write.rs: the Diff panel's Push. First, as git's own lines under the sentence may hold "fatal: " (the git row).
  [/^nothing was sent: the branch changed after this was shown \(new head (?<head>\S+)\)/, 'gitActions.err.changed'],
  [/^nothing was sent: the push URL of (?<remote>\S+) changed after this was shown/, 'gitActions.err.url'],
  [/^nothing was sent: where this pushes changed after this was shown \(now (?<remote>[^/\s]+)\/(?<branch>\S+)\)/, 'gitActions.err.target'],
  [/^not pushed: (?<remote>\S+) has newer commits on (?<branch>\S+)/, 'gitActions.err.newer'],
  [/^not pushed: git needs you to sign in/, 'gitActions.err.signin'],
  [/^not pushed: the pre-push hook failed/, 'gitActions.err.hook'],
  [/^not pushed: (?<remote>\S+) refused the push/, 'gitActions.err.refused'],
  [/^not pushed: this branch has no remote set and there are several/, 'gitActions.err.several'],
  [/^not pushed: this is the default branch$/, 'gitActions.err.default'],
  [/^not pushed: there are no new commits to push$/, 'gitActions.err.nothing'],
  [/^not pushed: /, 'gitActions.err.failed', 'gitActions.err.failed.todo'],
  [/^not committed: there are no changes to commit/, 'gitActions.err.commitNothing'],
  [/^not committed: the files changed since you opened this/, 'gitActions.err.commitChanged'],
  [/^not committed: the branch changed after this was shown \(new head (?<head>\S+)\)/, 'gitActions.err.commitMoved'],
  [/^not committed: finish the merge first/, 'gitActions.err.commitMerge'],
  [/^not committed: there is a file at the old name of (?<path>.+); commit all files/, 'gitActions.err.commitOldName'],
  [/^not committed: git needs your name and email/, 'gitActions.err.commitIdentity'],
  [/^not committed: /, 'gitActions.err.commitFailed', 'gitActions.err.failed.todo'],
  [/^a pull request for this branch already exists: #(?<pr>\d+)/, 'gitActions.err.exists'],
  [/^pushed, but the pull request was not created: gh (is not logged in|was not found)/, 'gitActions.err.pushedNoGh'],
  [/^pushed, but the pull request was not created/, 'gitActions.err.pushedNoPr', 'gitActions.err.failed.todo'],
  [/^no pull request: the title/, 'gitActions.err.title'],
  [/^no pull request: the description/, 'gitActions.err.body'],
  [/^no pull request: (?<remote>\S+) is not a GitHub repository/, 'gitActions.err.notGithub'],
  [/^no pull request: /, 'gitActions.err.noPr', 'gitActions.err.failed.todo'],
  [/^the pull request was created, but gh printed no link/, 'gitActions.err.noLink'],
  [/^Write with AI runs in Claude sessions only$/, 'gitActions.ai.claudeOnly'],
  [/^(?<agent>\S+) could not write it: (?<reason>[\s\S]+?)\.?$/, 'gitActions.ai.failed'],
  // ledger/lessons.rs and notes.rs: the user's yes to a lesson, and every change of a note. Early, as the OS's reason at the
  // end ("No space left on device") has a line of its own.
  [/^this lesson no longer waits$/, 'notes.err.gone'],
  [/^this lesson was already answered$/, 'notes.err.answered'],
  [/^th(?:is lesson was|ese lessons were) changed since$/, 'notes.err.changed'],
  [/^a lesson still waits for its answer$/, 'notes.err.open'],
  [/^both folders have lessons of a week, /, 'notes.err.twoWeeks'],
  [/^not kept, the lesson still waits: (?<reason>[\s\S]+?)\.?$/, 'notes.err.waits'],
  [/^it is not known whether this was saved; look at the notes: /, 'notes.err.unknown'],
  // ledger.rs: closed tasks have no place to go. Early, as the OS's reason at the end has a line of its own that names no file.
  [/^the ledger is full, and closed tasks cannot be moved to task-archive\.jsonl: /, 'err.h.taskArchive'],
  // storage_report.rs: also early, for the OS's reason at the end.
  [/^the data folder cannot be read: /, 'storage.errFolder'],
  // Lead structure: the playbook card's Apply when the file or the rules changed after the card was shown (a new card shows it).
  [/^playbook\.toml changed after this card was shown/, 'lead.rules.cardChanged'],
  // Receipts & 24h Undo in Digest (queue/receipt.rs).
  [/^Changed after this\. Not undone\.$/, 'digest.receipt.changedAfter'],
  [/^the 24-hour undo window has passed$/, 'digest.receipt.expired'],
  [/^this receipt cannot be undone$/, 'digest.receipt.notUndoable'],
  [/^already undone$/, 'digest.receipt.alreadyUndone'],
  [/^no such receipt$/, 'digest.receipt.missing'],
  [/^(?<count>\d+) open loops already: close some first$/, 'digest.receipt.loopsFull'],
  // The goal run's Start when the coordinator drafted again while the card was open.
  [/^the coordinator changed the direction; review it again/, 'goal.card.redrafted'],
  // The goal run's Start when the checkout moved after the card was drafted.
  [/^the checkout moved since this card; draft again/, 'goal.card.moved'],
  // A goal run's start or end error.
  [/^the checkout could not be read when this card was drafted; draft again/, 'goal.card.unread'],
  [/core disconnected|core is stopping/i, 'settings.err.core'],
  // The core's own wording only: SSH and agent output also says "timed out" or "Permission denied (publickey)".
  [/too many requests in flight/, 'settings.err.busy'],
  [/\(os error (1|13|30)\)/, 'settings.err.denied'],
  [/\(os error 28\)/, 'settings.err.full'],
  [/unknown (op|variant|field)|missing field/i, 'settings.err.version'],
  [/write the full path instead of ~/, 'settings.err.folderTilde'],
  [/absolute worktree folder may not contain/, 'settings.err.folderDots'],
  [/leaves the repository/, 'settings.err.folderOut'],
  [/worktree folder must be a path/, 'settings.err.folderLong'],
  [/^setting_loading$/, 'settings.err.loading'], // settings/useFeatureSetting.ts, not the core
  // Ticket 993, schedule/mod.rs `resume_ms`: a switched-off schedule whose date passed is switched on. Before the row below,
  // whose words it also holds.
  [/: change its time or remove it$/, 'schedule.pastOff'],
  [/schedule date is in the past/, 'schedule.past'],
  // codex_reset.rs: "codex is not signed in for this account".
  [/not signed in/i, 'err.signin', 'err.signin.todo'],
  // An agent's program that is not there: "claude --version: No such file or directory (os error 2)", "acp agent /x: ...".
  [/^(acp agent \S+|\S+ --version): No such file/, 'err.agentMissing', 'err.agentMissing.todo'],
  // The same on another machine, whose name stays in Details (machines/chat_relay.rs).
  [/^machine [\w.-]+: (?=acp agent |\S+ --version: )(?:acp agent )?(?<name>\S+)(?: --version)?: No such file/, 'problem.cause.missing'],
  // process.rs git_run: "git <subcommand>: <stderr>"; projects/mod.rs: git's last stderr line or "git failed".
  [/\bfatal: |^git failed$|^git [a-z-]+: /, 'err.git', 'err.git.todo'],
  // An OS "(os error 2)"; files/confine.rs: "not found", and "root unavailable" when the session's folder is gone (480).
  [/\(os error 2\)|No such file or directory|^not found$|^root unavailable$/, 'err.missing', 'err.missing.todo'],
  [/^session not found/, 'err.session', 'err.session.todo'],
  [/close live worktree sessions first/, 'err.liveSessions'],
  // sessions.rs: a composer Enter while a start question is on the screen (a queued row's send shows it).
  [/^agent_blocked: a question is on the screen/, 'err.agentBlocked'],
  // team.rs set_next_level (ticket 992): a level picked in a window that has not yet heard of the teammate's custom model.
  [/^a teammate with a custom model has no levels$/, 'level.customOn'],
  // Ticket 534: fixed core refusals that say what to do. account_signin.rs: `account {label:?} is in use; close its sessions
  // first` (Rust's quoted form); extensions.rs: `an extension named {name} already exists`; tree.rs: `duplicate group name {name}`.
  [/^account "(?<quoted>(?:[^"\\]|\\.)*)" is in use; close its sessions first$/, 'err.accountInUse', 'err.accountInUse.todo'],
  [/^an extension named (?<name>.+) already exists$/, 'err.extensionExists', 'err.nameTaken.todo'],
  [/^duplicate group name (?<name>.+)$/, 'err.groupExists', 'err.nameTaken.todo'],
  // Ticket 456, extensions.rs check_enabled: a window whose list is stale (another window turned an item off) sends it back unconfirmed.
  [/^(?<name>.+) was not turned on: it can run commands/, 'err.extensionUnread', 'err.extensionUnread.todo'],
  // Ticket 1059, session_context.rs may_refresh: the Context widget's Show breakdown raced a turn, a question or typed words.
  [/^context breakdown not sent: (?<why>.+)$/, 'err.contextNotSent'],
  // Ticket 536: the rest of 534's list that the window can show (the ticket's table names each place).
  // pressure/wait.rs `answer`: Start anyway or Cancel on a start that left the list meanwhile (it started or was dropped).
  [/^this start is no longer waiting for memory$/, 'err.memWait.gone'],
  // plugins.rs check_send: a message a plugin's check refused; its reason stays under Details.
  // plugins_online.rs get: Browse plugins could not read the online list (curl, HTTP or time limit); the cause stays under Details.
  // plugins_online.rs install: the kill list could not be read and none was read before, so the install waits.
  [/^(the plugin list could not be read: |the plugin safety list could not be read; try again later$)/, 'err.pluginNet', 'err.pluginNet.todo'],
  // plugins_online.rs: Browse plugins > Install met a catalogue this Nunchiro cannot use; nothing was installed.
  [/^(the catalogue entry .+ is not valid|the catalogue is not valid: |the catalogue's version \d+ is newer than this Nunchiro reads|the kill list is not valid: |the kill list's version \d+ is newer than this Nunchiro reads|.+ of .+ does not match the catalogue \(it changed after the catalogue was made\); nothing was installed)/, 'err.pluginCatalogBad', 'err.pluginCatalogBad.todo'],
  [/^Not sent\. The plugin "(?<name>[^"]+)" refused it: /, 'err.pluginRefusedSend', 'err.pluginRefusedSend.todo'],
  [/^answer the waiting decision first$/, 'err.decisionWaiting', 'err.decisionWaiting.todo'], // sessions.rs:6284
  [/^approve the agent first$/, 'err.agentNotApproved', 'err.agentNotApproved.todo'], // acp/add.rs:187,224
  [/^start a session in a project folder first$/, 'agents.sheet.startFirst'], // acp/add.rs:318
  [/^maximum (?<limit>\d+) retained PTYs; close an exited session first$/, 'err.sessionsMax', 'err.sessionsMax.todo'],
  [/^off: the PR view uses your gh; turn on live PR status first$/, 'err.prLiveOff', 'err.prLiveOff.todo'], // pr/mod.rs:694
  [/^a pairing from this address is already waiting; answer it on the Mac first$/, 'err.pairWaiting', 'err.pairAnswer.todo'], // http/pair.rs:191
  [/^too many pairings waiting; answer them on the Mac first$/, 'err.pairsMax', 'err.pairAnswer.todo'], // http/pair.rs:195
  [/^too many refused pairings from this address; try later$/, 'err.pairRefused', 'err.pairRefused.todo'], // http/pair.rs:186
  [/^browser-devices\.json is unreadable; fix or remove it first$/, 'err.devicesFile', 'err.devicesFile.todo'], // http/pair.rs:55
  [/^too many groups$/, 'err.groupsMax', 'err.groupsMax.todo'], // tree.rs:163
  [/^too many grouped projects$/, 'err.groupedMax', 'err.groupedMax.todo'], // tree.rs:179
  [/^session holder did not answer; the agent still runs$/, 'err.holderSilent', 'err.later.todo'], // sessions.rs:4189
  [/^codex did not answer in time$/, 'err.codexSlow', 'err.later.todo'], // codex_reset.rs:219
  [LOW_MEMORY, 'err.lowMemory', 'err.lowMemory.todo'], // pressure.rs HELD*
  [/^This Mac is low on memory, so the scheduled run was not started/, 'err.lowMemorySchedule', 'err.lowMemorySchedule.todo'], // pressure.rs HELD_SCHEDULE
  [/^too many themes loading; try again$/, 'err.themesBusy', 'err.later.todo'], // themes_online.rs:318
  // Ticket 551: files/search.rs:63 and :66, the two refusals a search shows.
  [/^search busy: try again in a moment$/, 'err.searchBusy', 'err.later.todo'],
  [/^not a folder$/, 'err.missing', 'err.missing.todo'],
  [/^no access to that folder$/, 'a11y.err.noAccess', 'a11y.err.noAccess.todo'], // tree.rs NO_ACCESS (ticket 880)
  [/^no permission to [r]ead (?<folder>.+)$/s, 'own.file.mode'], // tree.rs add_refusal: the folder's mode, which System Settings cannot fix ([r]: the own-sentences scan reads literals)
  // board/write.rs:7 and board/config.rs:89: the board's own refusals; the parser's reason stays under Details.
  [/^board\.toml changed, reloaded$/, 'err.boardChanged', 'err.boardChanged.todo'],
  [/^board\.toml line (?<line>\d+): /, 'err.boardLine', 'err.boardLine.todo'],
  // Ticket 578: the fixed core refusals a window request can return that 476 to 551 did not list. One line each: what happened
  // and what to do. sessions.rs (restart, resume, model and mode, worktrees), account_signin.rs, accounts.rs, files/confine.rs.
  [/^only an ended session can be restarted$/, 'err.c.restartLive'],
  [/^start this shell again by hand$/, 'err.c.restartShell'],
  [/^this session ran in a worktree; start it again there by hand$/, 'err.c.restartWorktree'],
  [/^(no resumable session of this agent|no conversation to continue)$/, 'err.c.noConversation'],
  [/^conversation is already running$/, 'err.c.convOpen'],
  [/^continuing on another account is for Claude sessions/, 'err.c.accountCarry'],
  [/^project is not a directory$/, 'err.c.projectFolder'],
  [/^no such path$/, 'err.c.noPath'],
  [/^(model switch in progress|a model switch is already running for this session|a mode change is already running for this session)$/, 'err.c.modelBusy'],
  [/^(the agent is working; switch when it is idle|a prompt is being submitted; switch when it is idle|Claude is still answering an earlier message; switch when it is idle)$/, 'err.c.agentBusy'],
  [/^(agent is not running|session is not running|the session ended)$/, 'err.session', 'err.session.todo'],
  [/^the worker that asked is closed: your answer was not given$/, 'err.session'],
  [/^(Codex's input box is not on the screen|Claude is not at its prompt|agent is not at its composer)/, 'err.c.notReady'],
  [/^bypass permissions is turned off by Claude's settings/, 'err.c.bypassOff'],
  [/^Allow Full access is off/, 'err.c.fullAccessLocked'],
  // caps.rs Refusal (ORCH-2 K3): a mode change or a raw Shift+Tab above a session's ceiling.
  [/^caps_escalation_denied: your ceiling is no private /, 'err.c.privateServer'],
  [/^caps_escalation_denied: the fixed permission mode of this agent /, 'err.c.agentFixedMode'], // sessions/handoff.rs
  [/^caps_escalation_denied: (the permission mode of the target session cannot|target session has broader (permissions|or unverified))/, 'err.c.targetMayMore'], // sessions/handoff.rs
  [/^caps_escalation_denied: /, 'err.c.capsCeiling'],
  [/^(unknown model|unknown effort for this model|invalid model or effort|pick one of the agent's models)$/, 'err.c.modelUnknown'],
  [/^this (session was resumed meanwhile; it can no longer be undone|close can no longer be undone)$/, 'err.c.undoLate'],
  [/^Side chat is temporary; open a new side chat$/, 'err.c.sideChat'],
  [/^worktree has unsaved work$/, 'err.c.wtDirty'],
  [/^invalid branch name$/, 'err.c.branchName'],
  [/^branch .+ no longer exists$/, 'err.c.branchGone'],
  [/^worktree removal in progress$/, 'err.c.wtRemoving'],
  [/^(managed worktree is missing|not a worktree of this project)$/, 'err.c.wtMissing'],
  [/^at most (?<count>\d+) accounts$/, 'err.c.accountMax'],
  [/^at most (?<count>\d+) sign-ins at once$/, 'err.c.signinMax'],
  [/ is already signing in$/, 'err.c.signinRunning'],
  [/^that does not look like a sign-in code$/, 'err.c.codeBad'],
  [/^(a code was already sent; start the sign-in again|the login no longer reads a code|this sign-in does not take a code now|unknown sign-in)$/, 'err.c.codeGone'],
  [/^account name must be 1-64 visible characters/, 'err.c.labelBad'],
  [/^(a registered account folder is never discarded|.+ is the agent's own config and is never removed)$/, 'err.c.accountKeep'],
  [/^(path not allowed|outside root)$/, 'err.c.pathOutside'],
  [/^(not readable|not a regular file or folder)$/, 'err.c.notReadable'],
  [/^not a PNG, JPEG, GIF or WebP image$/, 'err.c.imageKind'],
  [/^not a GitHub pull request link$/, 'err.c.prLink'],
  [/^icon (is over 256 KiB|must be a PNG, JPEG or SVG image)$/, 'err.c.iconBad'],
  [/^the editor did not open/, 'err.c.editorFailed'],
  [/^unknown project$/, 'err.c.projectGone'],
  [/^machine alias already listed/, 'err.c.machineName'],
  [/^Stop its sessions first$/, 'err.c.machineSessions'],
  [/^agents\.toml (is busy|changed)$/, 'err.c.agentsFile'],
  [/^(server|skill) name: letters, digits, - and _ only$/, 'err.c.nameChars'],
  [/^text is larger than 256 KiB; nothing was saved$/, 'err.c.textBig'],
  // Ticket 820: files/mod.rs `write`, the file view's Save (the window says the same for a text too big to send).
  [/^the file changed on disk since it was opened; nothing was saved$/, 'err.c.fileChanged'],
  [/^not a text file; it is not edited here$/, 'err.c.notText'],
  [/^(file is over 512 KiB; it is not edited here|the text is over 512 KiB; nothing was saved)$/, 'err.c.editBig'],
  // The window's own wording (chat/pending.ts:101 and :95, chat/useComposerSend.ts:391), no core text.
  [/^core did not answer$/, 'err.c.coreSlow'],
  [/^the core started nothing$/, 'err.c.startNothing'],
  [/^already answered$/, 'err.c.answered'],
  // http/layout.rs: `layout.toml line N: why`; the status bar adds that the last good layout is used.
  [/^layout\.toml line (?<line>\d+): /, 'err.layoutLine'],
  // Ticket 601 (F9): the reasons tests/errors-core-reasons.spec.ts found a user can reach with no line of their own. Each
  // pattern is the core's wording; the file names where it is written (crates/nunchiro-core/src).
  [/^text is in .*input box; send or clear it first$/, 'err.g.inputText'], // sessions.rs
  [/^account .* is signing in; (finish or )?cancel the sign-in first$/, 'err.g.accountSigning'], // sessions.rs, accounts.rs
  [/^account .* is in use by .*; close them first$/, 'err.g.accountBusy'], // sessions.rs, accounts.rs
  [/is the default for new sessions; pick another default first$/, 'err.g.accountDefault'], // accounts.rs
  [/^an? .+ account named .+ already exists$/, 'err.g.accountExists'], // accounts.rs
  [/^(theme server answered HTTP \d+|the request failed \(curl exit \d+\)|the request was stopped)$/, 'err.g.themeNet'], // themes_online.rs
  [/^that theme is not in the index$/, 'err.g.themeGone'], // themes_online.rs
  [/^(invalid machine (alias|host or user|port \(1-65535\))|duplicate machine alias)$/, 'err.g.machineInput'], // machines.rs, machines/discovery.rs
  [/^machine alias is not listed$/, 'err.g.machineGone'], // machines.rs, sessions.rs
  // Phase 3 PR 3: machine access (machines.rs `send_start`, agent_permission.rs `capped_args`, sessions/launch.rs, sessions/machines.rs).
  [/^(?:unsupported_version: )?(?<alias>\S+) runs an older Nunchiro that cannot keep this machine's access level/, 'machinesAccess.err.older'],
  [/^update Nunchiro on (?<alias>\S+) to approve folder trust from here$/, 'machinesAccess.err.updateRemoteAnswer'],
  [/^(?<alias>\S+) refused the remote folder-trust approval; check that SSH on \S+ runs the same Nunchiro binary, or answer it in this session's terminal$/, 'machinesAccess.err.remoteTrustRefused'],
  [/^trust this folder in the Nunchiro window$/, 'machinesAccess.err.trustWindowOnly'],
  [/^(?:approval_required: )?this machine is capped below Full access; (?:its start arguments set their own permission|the requested permission mode exceeds its cap)$/, 'machinesAccess.err.capped'],
  [/^Home sessions start only on their own Mac unless the machine has Full access$/, 'machinesAccess.err.home'],
  [/^(invalid project folder pair .*|at most 64 project folders per machine)$/, 'machinesAccess.err.folders'],
  [/^(project )?name must be 1-\d+ characters/, 'err.g.nameRule'], // tree.rs, projects/mod.rs
  [/^path is outside every project$/, 'err.g.pathProject'], // projects/mod.rs
  [/^this tool is not installed$/, 'err.g.updNotInstalled'], // agent_update.rs
  [/^(this tool is already updating|another npm update is running|this tool is updating; wait until the update finishes)$/, 'err.g.updBusy'], // agent_update.rs
  [/^(no confirmed update command for this tool|this install is not one its update command is for)$/, 'err.g.updManual'], // agent_update.rs
  // The subject is SubjectKind::label (approval/mod.rs) or `<agent> command` (approval/command.rs); `7` is the stand-in tests/core-reasons.ts gives a value.
  [/^(?:(?:widget|integration source|agent|agent command|7|\w+ command) (?:is not approved|changed since it was approved)|(?:widget|integration source|agent|agent command|7) changed since it was shown; review it again)$/, 'err.g.notApproved'],
  [/^(no branch to compare with|this branch shares no history with .+)$/, 'err.g.diffNoBase'], // diff/mod.rs
  [/^not a git folder$/, 'err.g.notGit'], // diff/mod.rs
  [/^no (server|extension) \S+$/, 'err.g.extGone'], // extensions.rs
  [/ is (a folder|a link|not a regular file); (nothing was saved|links are not followed)$/, 'err.g.extFile'], // extensions.rs
  [/^this pairing request has expired$/, 'err.g.pairExpired'], // http/pair.rs
  [/^gh is not logged in; run `gh auth login`/, 'err.g.ghLogin'], // pr_live.rs
  // pr_live.rs, pr/issues.rs: the Issues tab's GitLab source; the host form is built where the scan cannot see it.
  [/^glab is not logged in( to \S+)?(; run `glab auth login` in a terminal\.)?$/, 'err.h.signIn'],
  [/^act is not allowed for .+: turn on act in its permission sheet$/, 'err.g.actOff'], // widgets/act.rs
  [/^this Codex session was resumed or restored, so its launch arguments are not known/, 'err.g.codexArgs'], // sessions.rs
  [/^Codex arguments cannot set check_for_update_on_startup/, 'err.g.codexUpdateArg'], // sessions.rs, ticket 692
  [/^(decision needs live reconciliation|a permission request is not on the screen yet: try again|screen not current, try again|decision screen changed; refresh before answering)$/, 'err.g.answerRetry'], // sessions.rs, acp/mod.rs
  [/^(dialog choices must be answered in the agent terminal; only deny\/Esc is allowed|the screen cannot prove this request; answer in the terminal|decision is no longer on screen|persistent user configuration changes must be answered in the agent terminal|a permission takes allow once or deny only \(other options: answer in the terminal\)|the agent offers no allow-once option; reject it or answer in the agent)$/, 'err.g.answerTerminal'], // sessions.rs, acp/mod.rs
  [/^(agent is starting|agent is busy|switch when the agent is idle)$/, 'err.c.agentBusy'], // acp/mod.rs
  [/^(this agent reports no models|this agent did not report that model)$/, 'err.c.modelUnknown'], // acp/mod.rs
  [/^a teammate named (?<name>.+) already exists$/, 'err.nameTaken'], // team.rs; look 1117 v4f Home N-A: says the name, by the name field
  // approval/command.rs builds it from a const the core-reasons scan cannot see (`{agent} {DAMAGED}`), so it is not in GROUPS.
  [/^\S+ command file is damaged$/, 'err.h.fileBad'],
  [/^(?<file>(?:cursors|pins|names)\.json|log\.jsonl): /, 'unread.other'], // room.rs `state` and `log_ino`; no advice to remove it: it holds the messages
  [/^The change is saved, but the Board cannot be shown: /, 'unread.saved'], // board/mod.rs `save_then_read`
  // sessions.rs writes it inside `restore(format!(..))`, which the core-reasons scan cannot see, so it is not in GROUPS.
  [/^settings\.json write failed: .*; machines\.json rollback failed: .*; stores diverged$/, 'err.h.fileBad'],
  // sessions.rs worktree_parent and make_root build it in `map_err(|e| { format!(..) })` closures the scan cannot see either.
  [/^worktree folder [^;]+: /, 'err.h.io'],
  // Ticket 1122: core refusals a window request can return that had no line (errors-core-reasons.spec.ts).
  [/^invalid label in link$/, 'machines.linkBad'], // machines/share.rs: a label of dots passes the form's check
  [/^cannot read this Mac's ed25519 host key$/, 'err.g.hostKeyRead'], // machines/share.rs: Share this Mac
  [/^the Nunchiro home path has a space; a link's host key cannot be used$/, 'err.g.homeSpace'], // machines/discovery.rs
  // team.rs fresh_lead: LeaderDialog reads the same line for its own card; these rows are for any other place it shows.
  [/^(?<name>.+) did not finish its turn within (?<minutes>\d+) minutes, so it is still open and no new conversation started; the handover message was withdrawn$/, 'lead.freshStuck'],
  // Ticket 1191: a stuck Lead gets the late line at once (team/handover.rs `STUCK`), with either ending.
  [/^(?<name>.+) is stuck \(its agent process makes no progress\), so it is still open and no new conversation started; /, 'lead.freshAgentStuck'],
  // The core's only other ending is LATE_HANDED ("it already has the handover message ...").
  [/^(?<name>.+) did not finish its turn within (?<minutes>\d+) minutes, so it is still open and no new conversation started; /, 'lead.freshStuckHanded'],
  // Ticket 1130 B-L3, team.rs open_seat: Undo of a new conversation whose old one has no finished turn to continue.
  [/^the old conversation cannot be continued here; it is still in History$/, 'lead.newConvNoUndo'],
  // Round 6, team.rs fresh_lead: no one-press new conversation on a seat whose conversation could not be continued.
  [/^this agent cannot continue an old conversation, so a new one would lose this one$/, 'lead.newConvNoContinue'],
  // team/turnover.rs: the coordinator's old session ended while its handoff ran, or it has none to hand over.
  [/^(?<name>.+)'s session ended before (?:its note was checked|the fresh one started)$/, 'turnover.err.ended'],
  [/^(?<name>.+) has no open session$/, 'turnover.err.noSession'],
  // project_notes.rs: the start line's Undo on files the user edited, or a link; design first ended from elsewhere.
  [/^(?<file>.+) changed since Nunchiro wrote it, so the project notes were kept/, 'pnotes.err.changed'],
  [/ is a link; project notes are written only to real files$/, 'pnotes.err.link'],
  [/^this project is not designing first$/, 'pnotes.err.notDesigning'],
  [/^(?<file>.+) cannot be read \(.*\), so Nunchiro left it alone$/, 'pnotes.err.unreadable'],
  [/^(?<file>.+) is over \d+ KiB, so Nunchiro left it alone and added nothing$/, 'pnotes.err.tooBig'],
  [/^the project notes' record (?:cannot be read|does not match itself)/, 'pnotes.err.record'],
  [/^(?<file>.+) changed since Nunchiro wrote it, so the approved roadmap was not written over it/, 'pnotes.err.roadmapChanged'],
  [/^Somebody changed this card\. Look again\.$/, 'board.road.changed'], // ledger/road/place.rs
  [/^road: another write is running$/, 'board.road.busy'], // board/road.ts
  // team/skills.rs: SkillDiffCard Approve-time refusals.
  [/^skill [^:]+: SKILL\.md changed since this proposal was made; nothing was written$/, 'skillDiff.err.changed'],
  [/^skill [^:]+: staged proposal changed after the card was made; nothing was written$/, 'skillDiff.err.stagedChanged'],
  [/^skill [^:]+: staged proposal is missing$/, 'skillDiff.err.stagedMissing'],
  [/^skill [^:]+: staged proposal is not UTF-8$/, 'skillDiff.err.encoding'],
  [/^skill [^:]+: always-loaded skill metadata would be \d+ bytes \(must stay under \d+\)$/, 'skillDiff.err.budget'],
  [/^skill [^:]+: SKILL\.md contains a secret or credential and cannot be proposed$/, 'skillDiff.err.secret'],
  [/^skill [^:]+: diff changes \d+ lines \(limit is \d+\)$/, 'skillDiff.err.tooLarge'],
  // team/bot_skills.rs: per-bot local skill attach, remove, and restore refusals.
  [/^cannot move multi-file skill /, 'bots.skills.err.multiFileMove'],
  [/^global skill already exists at destination; refusing to overwrite$/, 'bots.skills.err.destExists'],
  [/^bot already has the maximum of (?<max>\d+) skills$/, 'bots.skills.err.maxSkills'],
  [/^global backup already exists for this skill$/, 'bots.skills.err.backupExists'],
  [/^(?:no disabled global backup found for skill .+|disabled global skill backup directory is missing)$/, 'bots.skills.err.backupMissing'],
  [/^bot not found$/, 'bots.skills.err.botNotFound'],
  [/^invalid skill name(?:: .+)?$/, 'bots.skills.err.invalidName'],
  [/^local skill not found: /, 'bots.skills.err.localNotFound'],
  [/^skill is not attached to this bot: /, 'bots.skills.err.notAttached'],
  [/^the project notes were written to since they started, so Undo no longer deletes them/, 'pnotes.err.written'],
  [/^[\s\S]+; the handover stopped$/, 'turnover.err.stopped'],
  [/^the fresh session did not start(?:: [\s\S]+)?$/, 'turnover.err.notStarted'],
  // Round 4, team.rs UNDO_STALE and undo_kept: an Undo that was refused or could not start changed and deleted nothing.
  [/^this seat changed since the new conversation opened, so nothing was undone; both conversations are in History$/, 'lead.newConvUndoStale'],
  [/^(?<error>[\s\S]+); nothing was deleted, and both conversations are in History$/, 'lead.newConvUndoKept'],
  // library/role_skills.rs, sessions/role_skills.rs: why a role cannot take a skill, and a save that the core refused.
  [/^skill ".+" lies inside the project (?:[^;]*\/)?(?<project>[^/;]+); a role takes only your own skills$/, 'roleSkills.no.project', 'roleSkills.no.own'],
  [/^skill ".+" is a restricted import; a role cannot carry it$/, 'roleSkills.no.outside', 'roleSkills.no.own'],
  [/^skill ".+" is too large: a role takes one of at most /, 'roleSkills.no.large', 'roleSkills.no.large.more'],
  [/^skill ".+" holds text that looks like a secret$/, 'roleSkills.no.secret'],
  [/^skill ".+" cannot be read as a skill$/, 'roleSkills.no.read'],
  [/^skill "(?<skill>.+)" was not found in your own skills$/, 'roleSkills.err.missing'],
  [/^skill "(?<skill>.+)" changed while you chose it; look at it again$/, 'roleSkills.err.changed', 'roleSkills.err.changed.more'],
  [/^skill "(?<skill>.+)" could not be saved$/, 'roleSkills.err.save'],
  [/^a folder of your own skills cannot be read$/, 'roleSkills.err.folder'],
  [/^the "always" texts of this role take /, 'roleSkills.err.long'],
  [/^the skills of this role changed while you chose; look at them again$/, 'roleSkills.err.other', 'roleSkills.err.other.more'],
  // machines/settings.rs: the skills of the roles on another Mac, and an app there that is too old for any remote setting.
  [/^(?:the roles of that Mac|the answer of .+) cannot be read$/, 'roleSkills.failed', 'roleSkills.failed.more'],
  [/^unsupported_version: (?<machine>.+) runs an older Nunchiro that does not support remote settings\. /, 'roleSkills.err.older', 'roleSkills.err.older.more'],
  // SET-2 PR 2C: remote settings scope errors (localized directly, no raw English text).
  [/^unsupported_version: (?:remote settings are read-only|.+ has a version mismatch; settings are read-only)/, 'settings.scope.errReadOnly'],
  [/^Could not confirm the previous change\. Read again first\.$/, 'settings.scope.errUncertain'],
  [
    /^(?:not available on a remote machine|start_at_login is local to this Mac and cannot be changed remotely|terminal history settings are local-only|script_widgets is local-only and cannot be changed remotely|enabling extensions that can run commands is local-only|usage_allow_link is a local folder grant and cannot run remotely|setting key .+ is local-only or not allowed on a remote machine|plugin install, remove, and run are local-only|operation is local-only and cannot run through machine settings)$/,
    'settings.scope.errLocalOnly',
  ],
  [/^role note must be at most \d+ characters$/, 'machines.roleNoteTooLong'],
  // hands/authority.rs: every refusal the Mac apps page can receive while saving.
  [/^(?:hands_effect_blocked: )?(?:confirm the Mac app settings first: |the Mac app settings changed since they were shown)/, 'step.err.handsConfirm'],
  [/^(?:hands_effect_blocked: )?this build cannot keep Mac app settings safely/, 'step.err.handsUnavailable'],
  [/^(?:hands_effect_blocked: )?there are too many Mac app settings/, 'step.err.handsLimit'],
  [/^(?:hands_effect_blocked: )?the Mac app settings were not saved: the Keychain /, 'step.err.handsKeychain'],
  [/^(?:hands_effect_blocked: )?the Mac app settings were not saved: /, 'step.err.handsSave'],
  // hands/policy.rs: a change on the Mac apps list that the core did not take.
  [/^(?:hands_effect_blocked: )?this (?:app is no longer on the list|bot is no longer in the team)$/, 'step.err.handsGone'],
  [/^(?:hands_effect_blocked: )?this bot may not use Mac apps$/, 'step.err.handsBotMayNot'],
  // browser/step.rs: a refused answer on a Step, Lease or pay card, and the app's refusal of a yes the page outgrew.
  [/^a payment has no yes in Nunchiro: pay by hand on the page, then close this card$/, 'step.err.payNoYes'],
  [/^this card takes allow_once or deny$/, 'step.err.answer'],
  [/^no such picture$/, 'step.err.noPicture'],
  [/^this card's No takes no words: press its No, then tell the bot in its chat$/, 'step.err.noText'],
  [/^step_stale: /, 'step.err.stale'],
  [/^hands_app_not_allowed: /, 'step.err.handsAppNotAllowed'],
  // hands/latch.rs: a Yes, or anything else for the helper, while the owner's stop holds.
  [UNSAVED_HANDS_STOP, 'step.err.handsStopUnsaved'],
  [/^(?:hands_app_denied: )?hands_stopped: /, 'step.err.handsStopped'],
  [/^hands_app_denied: lease_not_found: /, 'step.err.handsLeaseGone'],
  [/^guide_not_allowed(?:$|: )/, 'step.err.guide'],
  [/^hands_app_denied: /, 'step.err.handsAppDenied'],
  // sessions/hands.rs, server/hands.rs: a Yes of this Mac's window that could not run its action.
  [/^app_busy_by_other_chat: (?<chat>.+) uses (?<app>.+) now\. This card stays/, 'step.err.handsBusy'],
  [/^step_superseded: /, 'step.err.handsSuperseded'],
  [/^the approved action did not start, so nothing ran: /, 'step.err.handsNotStarted'],
  // hands/vault.rs, server/hands/fill.rs: the saved sign-ins. Nunchiro Hands sends the word, and the place it would fill.
  [/^hands_vault_locked: keychain_locked: /, 'step.err.vaultKeychain'],
  [/^hands_vault_locked: unsigned_build: /, 'step.err.vaultUnsigned'],
  [/^hands_vault_locked: (?:owner_declined|not_confirmed): /, 'step.err.vaultTouch'],
  [/^hands_vault_locked: (?:no_such_item|item_of_another_place): /, 'step.err.vaultItem'],
  [/^hands_vault_locked: item_not_removed: /, 'step.err.vaultStuck'],
  [/^hands_vault_locked: damaged_item: /, 'step.err.vaultDamaged'],
  [/^(?:hands_\w+: )?may_have_run: nobody can say whether the saved sign-in was deleted$/, 'step.err.vaultUnsure'],
  [/^(?:hands_\w+: )?no open card of this chat asks for a sign-in in this app$/, 'step.err.vaultNoCard'],
  [/^(?:hands_\w+: )?code_not_ready: /, 'step.err.codeUsed'],
  [/^(?:hands_\w+: )?(?:browser_by_hand|embedded_page_by_hand|address_not_encrypted|frame_origin_mismatch|address_unread)(?:: |$)/, 'step.err.fillByHand'],
  [/^(?:hands_\w+: )?a code is shown only while you work in the app yourself$/, 'step.err.codeByHand'],
  [/^(?:hands_\w+: )?the window for the password did not open$/, 'step.err.vaultSheet'],
  [/^(?:hands_\w+: )?Nunchiro Hands sent a list of sign-ins that cannot be read$/, 'step.err.vaultList'],
  [/^(?:hands_\w+: )?(?:a core started by an agent cannot use the saved sign-ins|pick the sign-in on this card in the Nunchiro window on this Mac|saved sign-ins are for the Nunchiro window on this Mac only)$/, 'step.err.vaultWindow'],
  // hands/taint.rs: Clear sign-in lock could not write the list of locks.
  [/^the sign-in lock stays: /, 'step.err.handsLockStays'],
  // Older remote cores return this wording when refusing a Side chat on an unsupported agent kind.
  [/^Side chat requires Claude or Codex$/, 'err.h.notFor'],
  // grants.rs (nunchiro-safety) and sessions/launch.rs: explicit --no-mcp on an unproved non-Home ACP runtime.
  [/^(?:this ACP runtime|ACP runtime variant .+) does not support --no-mcp isolation \(native MCP isolation is not proved\)$/, 'err.h.notFor'],
  // Ticket 601 r2: the reasons that share a next step (src/errors-groups.ts).
  ...GROUP_ROWS,
];

/** Known lines that name the whole failure, so no raw text is kept under Details. */
const SAYS_ALL: Key[] = [
  'schedule.past',
  'schedule.pastOff',
  'gitActions.err.changed',
  'machinesAccess.err.updateRemoteAnswer',
  'machinesAccess.err.remoteTrustRefused',
  'machinesAccess.err.trustWindowOnly',
  'roleSkills.err.older',
  'settings.scope.errReadOnly',
  'settings.scope.errUncertain',
  'settings.scope.errLocalOnly',
  'settings.err.changed',
  'autoUse.incomplete',
  'autoUse.offRefusal',
  'autoUse.max',
  'settings.err.loading',
  'board.road.busy',
];

/** A refusal in the window's own plain words (the layout editor's): shown as written, never the generic line (ticket 599). */
export class OwnWords extends Error {}

/** `group`: a ticket 601 group line, shared by many reasons, so the raw words are the only part that names this one. */
export type Explained = { what: string; todo: string; details: string; known: boolean; group?: boolean };

/** The raw text of an error: what goes under Details. */
export const rawError = (e: unknown) => String(e instanceof Error ? e.message : e).trim();

/** `t` in the window's shown language, for code with no `t` of its own (hooks, class components). */
export const docT = () => makeT((typeof document === 'undefined' ? 'en' : document.documentElement.lang || 'en') as Language, typeof navigator === 'undefined' ? 'en' : navigator.language);

/** A status-bar note: plain words, and for a failure the raw text it shows as the note's tooltip. */
/** `session`: the session the failure is about (v9-Home-S3-5): the note leaves when another one is shown, and fades. */
/** `action`: one quiet button after the words (a held start's Start anyway); a press closes the note and runs it. */
export type Note = string | { text: string; details: string; session?: string; action?: { label: string; tip: string; run: () => void } };
export const errorNote = (text: string, e: unknown, session?: string): Note => ({ text, details: rawError(e), ...(session ? { session } : {}) });

/** A window start's low-memory hold as a note naming the agent, with Start anyway (`again`: the same start, past the hold);
 *  null for any other refusal. */
export const heldNote = (t: T, e: unknown, agent: string, again: () => void): Note | null =>
  isHeld(e) ? { text: isLowMemory(e) ? t('err.lowMemory.agent', { agent }) : rawError(e), details: rawError(e), action: { label: t('err.startAnyway'), tip: t(isLowMemory(e) ? 'err.startAnyway.tip' : 'plugins.startAnyway.tip'), run: again } } : null;

/** Typed refusal codes with direct 1:1 i18n mappings, checked before regex fallback when a
 *  `CoreRefusal` carries a structured WebSocket `refusal.code` (ADR 0004). */
export const CODE_MAP: Partial<Record<KnownRefusalCode, [Key, Key?]>> = {
  too_many_requests: ['settings.err.busy'],
  session_not_found: ['err.session', 'err.session.todo'],
  screen_not_current: ['err.g.answerRetry'],
  step_stale: ['step.err.stale'],
  hands_app_not_allowed: ['step.err.handsAppNotAllowed'],
  trust_window_only: ['machinesAccess.err.trustWindowOnly'],
  core_stopping: ['settings.err.core'],
  core_quitting: ['settings.err.core'],
  no_teammate: ['err.g.extGone'],
  search_canceled: ['err.h.later'],
};

/** What happened, what to do, and the raw text for Details. `foreign`: the text comes from another program (SSH), so it is
 *  never matched to a sentence about Nunchiro. Anything not listed gets the generic line and keeps its words in Details. */
export function explainError(t: T, e: unknown, foreign = false): Explained {
  const details = rawError(e);
  if (e instanceof OwnWords) return { what: details, todo: '', details: '', known: true };
  if (!foreign && e instanceof CoreRefusal && (e.wireCode || e.hasExplicitRefusal)) {
    if (!e.knownCode) {
      // Unknown or malformed explicit refusal code (ADR 0004): display cleanly and never imply retry or approval.
      return { what: t('err.failed'), todo: t('err.failed.todo'), details, known: false };
    }
    const mapped = CODE_MAP[e.knownCode];
    if (mapped) {
      return {
        what: t(mapped[0]),
        todo: mapped[1] ? t(mapped[1]) : '',
        details: SAYS_ALL.includes(mapped[0]) ? '' : details,
        known: true,
      };
    }
  }
  const candidate =
    !foreign && e instanceof CoreRefusal && e.knownCode && details.startsWith(`${e.knownCode}: `)
      ? details.slice(e.knownCode.length + 2)
      : details;
  const known = foreign
    ? undefined
    : (KNOWN.find(([re]) => re.test(details)) ?? (candidate !== details ? KNOWN.find(([re]) => re.test(candidate)) : undefined));
  if (!known) return { what: t('err.failed'), todo: t('err.failed.todo'), details, known: false };
  const matched = known[0].exec(details) ?? (candidate !== details ? known[0].exec(candidate) : null);
  const groups = matched?.groups;
  // `quoted`: a name in Rust's `{:?}` form; only `\"` and `\\` are undone (an account label has no control characters).
  const args = groups?.quoted === undefined ? groups : { name: groups.quoted.replace(/\\(["\\])/g, '$1') };
  // Ticket 991 C2: a plain check whose sentence says everything has no Details (the core's words add nothing).
  return { what: t(known[1], args), todo: known[2] ? t(known[2], args) : '', details: SAYS_ALL.includes(known[1]) ? '' : details, known: true, group: GROUP_ROWS.includes(known) || undefined };
}

/** For a one-line place with no Details (the pairing page, a theme's line): a known failure's plain line, else the raw
 *  words, which there say more than "Details below.". */
export function knownOrRaw(t: T, e: unknown): string {
  const { what, todo, details, known } = explainError(t, e);
  return known ? (todo ? `${what} ${todo}` : what) : details;
}

/** The message line alone, for a place with no room for Details (a tooltip, a short note). */
export function plainError(t: T, e: unknown, foreign = false): string {
  const { what, todo } = explainError(t, e, foreign);
  return todo ? `${what} ${todo}` : what;
}

/** For a one-line place with no Details below it and no click to copy: a known failure's plain line, else "That did not
 *  work." The raw words stay out of the window. */
export function lineError(t: T, e: unknown, foreign = false): string {
  const { what, todo, known } = explainError(t, e, foreign);
  return known && todo ? `${what} ${todo}` : what;
}

/** The message for a status-bar note or a tooltip, where the raw text is not "below": a click copies it instead. */
export function notePlain(t: T, e: unknown, foreign = false): string {
  const { what, todo, known } = explainError(t, e, foreign);
  return known ? (todo ? `${what} ${todo}` : what) : `${what} ${t('err.failed.tip')}`;
}

/** For a tooltip, where nothing sits below: the plain line, and the raw words in brackets after it when the line does not name
 *  this failure (an unknown one, or a group line such as "Details below say why", where nothing is below). */
export function tipError(t: T, e: unknown, foreign = false): string {
  const { what, todo, details, known, group } = explainError(t, e, foreign);
  const line = todo ? `${what} ${todo}` : what;
  return !known ? `${what} (${details})` : group && details ? `${line} (${details})` : line;
}

/** A failure: the plain line, `retry` (for a read that left the page with nothing to show), and the raw text under a
 *  closed Details. */
/** `anyway`: a low-memory hold's Start anyway, the same start past the hold. */
export function ErrorLine({ t, error, retry, anyway, className = 'conflict', foreign, field }: { t: T; error: unknown; retry?: () => void; anyway?: () => void; className?: string; foreign?: boolean; field?: string }) {
  if (!error) return null;
  const { details } = explainError(t, error, foreign);
  return (
    <div className={className} role="alert" data-error="plain" data-field={field}>
      {plainError(t, error, foreign)}
      {retry && (
        <button type="button" className="btn q sm sretry" onClick={retry} /* design book, error line: Retry is quiet small */>
          {t('settings.kit.retry')}
        </button>
      )}
      {anyway && isHeld(error) && (
        <span className="held-act">
          <button type="button" className="btn" data-tip={t(isLowMemory(error) ? 'err.startAnyway.tip' : 'plugins.startAnyway.tip')} onClick={anyway}>
            {t('err.startAnyway')}
          </button>
        </span>
      )}
      <ErrorDetails t={t} details={details} />
    </div>
  );
}

/** The failures of several settings that share one place: none hides another or its Try again. The same text shows once. */
export function ErrorLines({ t, all, className }: { t: T; all: [error: string, retry?: () => void][]; className?: string }) {
  return [...new Set(all.map(([error]) => error))].map((error) => {
    const again = all.flatMap(([e, retry]) => (e === error && retry ? [retry] : []));
    return <ErrorLine key={error} t={t} error={error} retry={again.length ? () => again.forEach((retry) => retry()) : undefined} className={className} />;
  });
}

/** The raw text, closed under a Details line; nothing when there is none. */
export function ErrorDetails({ t, details }: { t: T; details?: string }) {
  if (!details) return null;
  return (
    <details className="err-details">
      <summary>{t('err.details')}</summary>
      {details}
    </details>
  );
}

/** Ticket 476: a failure's note: plain words; a click (or Enter) copies the raw reason, also shown as its tooltip; × closes it. */
export function FailedNote({ t, note, onDismiss }: { t: T; note: Exclude<Note, string>; onDismiss?: () => void }) {
  const [copied, setCopied] = useState<boolean | null>(null);
  useEffect(() => {
    if (copied === null) return;
    const id = setTimeout(() => setCopied(null), 1500);
    return () => clearTimeout(id);
  }, [copied]);
  return (
    <>
      {/* Written inside the click: WebKit drops a clipboard write once the gesture is gone. */}
      <button type="button" className="pane-note" data-tip={note.details} onClick={() => void copyText(note.details).then(setCopied)}>
        {copied === null ? note.text : t(copied ? 'about.copied' : 'about.copyFailed')}
      </button>
      {note.action && (
        <button type="button" className="btn pane-note-act" data-tip={note.action.tip} onClick={() => (onDismiss?.(), note.action!.run())}>
          {note.action.label}
        </button>
      )}
      {onDismiss && (
        <button type="button" className="pane-note-x" aria-label={t('tree.dismiss')} onClick={onDismiss}>
          ×
        </button>
      )}
    </>
  );
}
