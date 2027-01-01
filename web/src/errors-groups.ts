// Ticket 601 round 2: the core reasons a user can reach that share a next step, one plain line per group (`err.h.*`, 8
// languages, src/i18n/areas/errors-groups.ts). Each entry is the core's wording with `{}` for a value; `tests/core-reasons.ts`
// finds the same wording in the core source, and tests/errors-core-reasons.spec.ts fails when a reason here is gone from it.
import type { Key } from './i18n';

const esc = (s: string) => s.replace(/[.*+?^$()|[\]\\]/g, '\\$&').replace(/\{\}/g, '[\\s\\S]+?');
/** One KNOWN row for the templates: the whole message, with `{}` standing for any value. */
const row = (what: Key, templates: string[], todo?: Key): [RegExp, Key, Key?] => [new RegExp(`^(?:${templates.map((t) => TIGHT[t] ?? esc(t)).join('|')})$`), what, todo];
/** A template whose `{}` is one of a few fixed words in the core (`7` is the stand-in tests/core-reasons.ts gives a value). */
const TIGHT: Record<string, string> = {
  'too many {}': 'too many (?:pins|added projects|fold keys|7)',
  'duplicate in {}': 'duplicate in (?:pins|added projects|fold keys|7)',
};

// A template that starts with a value (`{} was not found`, `{} is not a folder`, `line {}: {}`, `over {} bytes`, ...) also catches a
// reason of that shape built at run time. These rows come last in KNOWN, so an earlier row still wins; a future core reason of such a
// shape gets its group line silently, so read the line before adding a template like that.
export const GROUPS: Record<string, string[]> = {
  'err.h.later': [
    'read-only sessions cannot claim board items', 'only the owner can claim this board item',
    'board item is not ready', 'board item already claimed; retry after the lease expires',
    'Codex could not refresh the source account. Sign in again before starting workers.',
    'journal not open', '{} is busy: not closed', // events.rs; sessions.rs: Close idle on a session that is working or waiting
    'machine is already being forgotten', 'machine channel is still closing; retry removal', 'machine start in progress; retry removal', 'machine is being forgotten',
    'a new conversation is already being opened', // team.rs: a second New conversation (or its Undo) while the first one opens
    'memory unavailable', // team/memory.rs: a memory write's lock was lost to a panic; the next try works
    'a check is running', '{} is signing in', 'agent commands are busy', 'chat cache busy', 'chat append already pending', 'chat append exceeded hook wait',
    'search canceled', 'already loading that theme', 'request failed', 'could not start the request; try again', 'could not start the sign-in: {}',
    '{}; the agent still runs', '{} already running',
    'Codex did not stop ({}); nothing changed', '{} has not reported its conversation id yet',
    '{}; current line not cleared: a dialog is focused or the screen is not current', '{}; current line cleared', '{}; current line could not be cleared: {}', 'not imported',
    "fast mode is available after Claude's first reply", // sessions/claude_modes.rs (fast mode, ultracode, restart); nightly 11-21
    "a test message is running", // acp/turn.rs: Send test message while one runs
    "no role named {}", "staffing_model_conflict: the running model does not match the staffed seat",
    '{} is still switching, try again in a moment', 'its model or thinking level is not set yet', // sessions/handoff.rs, acp/switch.rs: a pick of an ACP agent still goes in
    'the last change of the Lead is not saved yet; try again in a moment', // sessions/wake.rs: a model switch or a new start directly after a New Lead that could not be saved
    'a queued hand-off requires another model or thinking level; wait for it or cancel it first', // sessions/handoff.rs: a model switch while a pinned hand-off is queued
    'could not reach OpenRouter to check key limits', 'could not reach OpenRouter to check credits',
  ],
  'err.g.extGone': [
    "start_receipt_stale: session {} is no longer live",
    "no task {}", "no note {}", "no open loop {}", // ledger.rs, notes.rs, roles.rs, sessions.rs: merge card, role card, Settings > Notes, way menu (ticket 991)
    "no teammate {}", // team.rs (ticket 970)
   
    'ask {} already timed out', 'unknown account "{}" for {}; see nunchiro account list', 'unknown account "{}"; the accounts are: {} (or own)', 'unknown {} account', "this conversation's account is no longer in the account list", 'no agent "{}" in agents.toml',
    'the agent no longer reports this sign-in method', 'no update is running', 'board decision not found', 'board session not found', 'linked board session not found', 'manual card not found', 'waits_on card not found: {}', 'attached session not found: {}',
    'board column not found', 'board card not found: {}', 'new board card not found', 'fork message unavailable',
    'not a changed file', 'unknown service', 'no such device', 'browser connection revoked or not tracked', 'conversation {} is not in the agents\' folders', 'not a transcript under the agent\'s folder',
    'that library is not pinned', 'remote decision not found', 'retry needs a listed machine alias', 'unknown clone', 'no such schedule', 'session has no log', 'unknown group {}', 'token not found', 'decision not found',
    'message not found in this room', 'ask not found in this room', 'send not found', 'send is not queued', 'worktree not managed or outside grants', 'worktree not managed',
    "plugin {} has no panel, command or check {}", "plugin {} has no setting {}", "plugin {} has no command {}", "no run of {} to read", "no plugin {}", // plugins.rs: a plugin or part that left since the window read the list
    "no trigger {}", "install card is no longer waiting", // schedule/triggers.rs: Pause on a trigger's card after the trigger was removed
    'this question is no longer open', // ledger/item_ops.rs: an item question answered after its task asked another
    'this question was answered already', // sessions/room/lead_first/answer.rs: the Lead or the owner answered it first
    'unknown skill: {}', // library/index.rs: skill lookup in library index
    'OpenRouter sign-in attempt not found',
  ],
  'err.h.fileBad': [
    '--max-parallel must be between 1 and 32', 'invalid fanout plan', 'fanout has a cycle or unknown dependency',
    '{}: not a regular file', 'the outward hook could not be written', // events.rs: a journal day file; sessions/spawn.rs: Codex's hooks file has no hook list
    'a set-aside sessions.json is kept: its sessions would stay at the old folder', // sessions/locate.rs: Locate (ticket 1040); the Problems row names the folder
    "ledger.json: {}", "ledger.json has version {}, this build reads 1 or 2 with assignment receipts", "notes.json: {}", "notes.json has version {}, this build reads 1", "loops.json: {}", "loops.json has version {}, this build reads 1", "roles.json: {}", "roles.json has version {}, this build reads 1", "{}.json: {}", // ledger.rs, notes.rs, roles.rs, sessions.rs: merge card, role card, Settings > Notes, way menu (ticket 991)
    // team/bots.rs (ticket 1168): a bots.json this build cannot read, and what a bot in it may not say.
    "bots.json is too large", "bots.json: {}", "bots.json has version {}, this build reads 1", "bots.json holds an id that is not a bot id: \"{}\"", "bots.json: {}: a face is two plain words", "bots.json: {}: {}", "team.json has too many backups; move some away", "SOUL.md: {}",
    "a bot runs Claude, Codex or an ACP agent", "a bot in a seat has no other project", "a pinned model has its own effort", "a lead seat names its project, another seat names none", "unknown variant `{}`, expected `none`, `chief` or `lead`", "a pinned rule names its model, a follow rule names none", "unknown variant `{}`, expected `follow` or `pinned`",
    'schedules.json has no folder', "team.json is too large", "team.json: {}", "team.json has version {}, this build reads 1", "team.json holds an id that is not a teammate id: \"{}\"", "teammate project {}: {}", // team.rs (ticket 970)
   
    'the conversation\'s record could not be copied: {}', 'the other account holds something that is not a record under this conversation\'s name; nothing was copied', '{} must not be a symlink', '{} is not a regular file', 'invalid {}: {}', 'invalid {}: larger than 1 MiB', 'invalid {}: version', 'invalid {}: account entry',
    'agents.toml is too large', 'invalid agents.toml: {}', 'invalid agents.toml: {}: display: that name belongs to another agent', 'invalid agents.toml: bad or repeated name "{}"', 'invalid agents.toml: {}: command must be an absolute path', 'invalid agents.toml: {}: bad args', 'invalid agents.toml: {}: env holds variable names only', 'invalid agents.toml: {}: display: {}',
    '{}; fix agents.toml, then run the check again', '{} command: {}', 'unsupported approvals store version', 'invalid approvals store relationship',
    'settings.stale_minutes must be 1 to 1440', 'settings.done_days must be 1, 7 or 30', 'invalid board store: {}', 'unsupported board store version', 'invalid board seen markers', 'invalid board held drag relationship', 'invalid board resolutions', 'invalid board store columns', 'invalid board store column relationship', 'duplicate board store state', 'invalid board manual card relationship', 'invalid board card history', 'invalid board waits_on relationship', 'board.toml disappeared during reload', 'board store exceeds 8 MiB', 'invalid or oversized {}', 'board file exceeds limit',
    'unsupported sources version', 'line 1: {}', 'line 1: integration source must be a regular file', 'line 1: integration source exceeds 1 MiB', 'line {}: {}', 'line 1: at most 4096 cards', 'line 1: invalid or duplicate card id', 'line 1: invalid card text', 'line 1: invalid card URL', 'line 1: URL must use http or https with a host',
    'board.toml: settings is not a table', 'board.toml: {}', 'board.toml would exceed 1 MiB',
    'chat log is not a regular file', 'oversized chat log record', 'invalid chat log event', 'invalid chat log identity', 'invalid empty chat log', 'chat log count overflow', 'incomplete chat log', 'invalid chat append event', 'oversized chat append event', 'invalid chat log range', 'invalid chat data offset', 'invalid chat cursor relation',
    'invalid or oversized chat metadata', 'invalid chat metadata: {}', 'unsupported Stop store version', 'invalid Stop lock', 'invalid or unsupported chat metadata', 'transcript is not a regular file',
    'the log is too large', 'trust_level for {} is not trusted or untrusted', 'cannot read {} ({})', 'over {} bytes', 'sandbox_mode in {} is not a string', 'send log limit exceeded', 'invalid send log relationship', 'invalid send queue relationship',
    '{} (kept untouched: fix or remove it to save layout changes)', '{}: {} (kept untouched: fix or remove it to save layout changes)', '{} (kept untouched)', 'layout: {}',
    '{} is not a regular file under 4 MiB', 'libs.json: not a regular file', 'version {} is not read here', 'entry {}{} is not consistent', 'too many entries', 'auto-allow names something other than one cdnjs library', 'defaults_offered names something other than distinct cdnjs libraries', 'manifest: {}', 'manifest: version 1 expected',
    'invalid machines store: {}', 'unsupported machines store version', 'ssh control folder {}: {}', 'ssh control folder {} is not a plain folder; refused', 'ssh control folder {} is owned by another user; refused', 'ssh control folder {} has mode {}, not 0700; refused', 'ssh control path {} is too long', 'invalid machines settings: {}', 'machine {} display_name must be stored on machine entry, not policy',
    'invalid queue file', 'invalid queue: {}', 'invalid queue: expected an object', 'queue limit exceeded', 'invalid queue session', 'invalid queue relationship', 'invalid event identity', 'invalid owner item', 'queue store exceeds limit', 'invalid resume queue identity', 'prior queue session missing', 'invalid room log',
    '{} is not a regular file or is too large', '{} is too short', '{}: unknown version {}', '{}: entry {} was not written by this core', '{}: duplicate id or relative project in {}', 'export folder is not a private folder', 'data folder must not be a symlink', 'scrollback is not a file',
    'invalid settings: {}', 'invalid worktree store', 'invalid worktree store: {}', 'invalid worktree store relationship/version',
    'invalid metadata: {}', 'invalid metadata: expected an object', 'invalid metadata relationship', 'state file has no name', 'state file is not a regular file', 'state file has no folder', 'no free name to set the state file aside', 'state file changed while it was set aside', '{} would be {} bytes, over its {}-byte limit; nothing was written',
    'tree.toml: {}', 'tree.toml is not a regular file or is too large', 'tree.toml: unsupported version', 'tree.toml is not a regular file', 'tree.toml would exceed its size limit', 'widget cache must not be a symlink', 'source cache must not be a symlink', 'widgets folder must not be a symlink',
    'invalid {} name', '{} folder must not be a symlink',
    'sessions.json: {}', 'invalid outbox domains', 'queue store is not an object', 'the Home seat lock hook could not be written', // ticket 1002 (Home chief of staff, Outbox), worktree sharing; nightly 11-21
    "plugin {}: {}", "missing plugin.toml", "plugin.toml is not UTF-8", "plugin.toml is too large", "plugin.toml id \"{}\" is not its folder's name \"{}\"", "plugin.toml needs a {}", "plugin.toml text has a hidden, control or bidi character", "a plugin has at most {} panels and commands", "two panels or commands are named \"{}\"", "setting key \"{}\" is invalid or repeated", "choice setting {} needs choices", "setting {} default: {}", // plugins.rs, approval/mod.rs: a plugin folder Settings > Plugins lists with its fault
    "a plugin has at most {} shortcuts and {} status items", "shortcut {}: no command \"{}\"", "shortcut \"{}\" is invalid or repeated: use modifiers with Meta among them, then one key, as Meta+Shift+KeyH", "status item \"{}\" is invalid or repeated", "status item {}: its text is 1 to 24 plain characters", "status item {}: no command \"{}\"", // plugins.rs: a plugin's [[keybinding]] and [[status]]
    "skill {}: SKILL.md is over 64 KB", "skill {}: SKILL.md has a hidden or bidi character the review would not show", "skill {}: SKILL.md has a tab or control character; only plain lines and spaces", "skill {}: SKILL.md has a !`command`, which Claude runs when the skill loads; a plugin skill is text only", "skill {}: its SKILL.md name is not the folder's name", "skill {}: SKILL.md frontmatter has \"{}\"; only name and description, since keys such as hooks or allowed-tools run commands", "skill {}: SKILL.md frontmatter needs its name", "skill {}: no {}", "skill {}: SKILL.md is not UTF-8", "skill \"{}\" is invalid or repeated, or past {} skills", // plugins/skills.rs, plugins.rs: a plugin skill the Plugins page cannot approve
    "a link or a file is in the way at plugins/{}: move it away first", "skill folder is a symlink or file", // plugins_online.rs: Browse plugins > Install
    "skill folder unreadable: {}", "skill file unreadable: {}", "existing skill file is unsafe or oversized", "existing skill file unreadable: {}", // team/bot_skills.rs: bot-scoped skill I/O
    "local skill is not a readable directory", "local skill is not a readable directory: {}", "local skill entry is neither a directory nor a symlink", "skill file not found: {}", "disabled global backup metadata mismatch", "backup metadata missing symlink target", // team/bot_skills.rs: local skill and backup validation
    "unsupported bot reach version: {}", "bot reach folder is a symlink or file: {}", "bot reach folder unreadable: {}", "bot reach folder unsafe: {}", "bot reach sidecar is a symlink or non-regular file", "bot reach sidecar unreadable: {}", "bot reach sidecar exceeds size limit", "bot reach sidecar invalid: {}", "bot reach sidecar not removed: {}", // team/reach.rs: bot reach sidecar I/O
    "skill {}: unreadable SKILL.md: {}", "skill {}: SKILL.md escapes bundle root", "skill {}: SKILL.md is not valid UTF-8", "skill {}: file {} unreadable: {}", "skill {}: file {} escapes bundle root", "skill {}: file {} is not valid UTF-8", "{}: exceeds max size ({} bytes > {} bytes)", "{}: exceeds max size ({} bytes)", // library/{index,project,scan}.rs: skill library bundle validation and scanning
    "OpenRouter provider folder must not be a symlink", "known.toml: {}", "known.toml service \"{}\" must not define a command or args", "known.toml service \"{}\" must not set acp = true", "known.toml agent \"{}\" requires command", "known.toml agent \"{}\" requires acp",
    'mcp_catalog_invalid', 'mcp_grant_denied',
    'delegation_binding', 'soul_changed', 'delegation_disabled', 'home_bot', 'private_bot',
    'skill_scope_invalid: the skill "{}" cannot be used here: {}', 'skill_scope_invalid: the personal skills folder cannot be read', 'skill_scope_invalid: the plugin list {} cannot be read',
  ],
  'err.h.skillStage': ['skill_scope_invalid: cannot stage private skills', 'skill_scope_invalid: cannot copy private skills'],
  'err.h.skillRead': ['skill_scope_invalid: cannot read Codex settings'],
  'err.h.skillFormat': ['skill_scope_invalid: invalid Codex settings', 'skill_scope_invalid: cannot encode Codex settings'],
  'err.h.skillCount': ['skill_scope_invalid: private skill count differs from approval'],
  'err.h.skillSource': ['skill_scope_invalid: invalid skill source', 'skill_scope_invalid: invalid skill file name', 'skill_scope_invalid: invalid skill name', 'skill_scope_invalid: cannot verify skill bundle'],
  'err.h.skillFolder': ['skill_scope_invalid: cannot locate private skills', 'skill_scope_invalid: cannot list private skills', 'skill_scope_invalid: private skills folder is a link'],
  'err.h.skillFiles': ['skill_scope_invalid: cannot scan shared skills', 'skill_scope_invalid: cannot read skill file'],
  'err.h.skillSession': ['skill_scope_invalid: invalid session identifier', 'skill_scope_invalid: missing vault session', 'skill_scope_invalid: missing session grants'],
  'err.h.skillAccess': ['skill_scope_invalid: skill not approved for this bot', 'skill_scope_invalid: skill not approved for this session'],
  'err.h.skillChanged': ['skill_scope_invalid: approved skills or servers changed'],
  'err.h.skillShell': ['skill_scope_invalid: shell sessions cannot use skills'],
  'err.h.skillOptions': ['skill_scope_invalid: launch options override skill limits'],
  'err.h.skillVault': ['skill_scope_invalid: cannot enforce vault restrictions'],
  'err.h.skillVaultCheck': ['skill_scope_invalid: vault folder is a link', 'skill_scope_invalid: cannot locate the vault', 'skill_scope_invalid: cannot verify vault skill'],
  'err.h.skillClaude': ['skill_scope_invalid: cannot check Claude settings', 'skill_scope_invalid: cannot locate Claude settings', 'skill_scope_invalid: invalid Claude tool restrictions'],
  'err.h.skillHome': ['skill_scope_invalid: missing private Codex home', 'skill_scope_invalid: cannot locate the user home'],
  'err.h.skillBot': ['skill_scope_invalid: cannot read bot instructions'],
  'err.h.sharedSkillFolders': ['skill_scope_invalid: too many shared skill folders'],
  'err.h.codexOwnSkills': ["skill_scope_invalid: Codex added its own skills, and this session may not have them. Update Codex, then start again"], // library/project.rs `verify_mounts`
  'err.h.limit': [
    'start_breaker_open: staffing paused for this place; resume task {} as owner',
    'only the place coordinator or core may staff, up to depth 2',
    'start_breaker_open: staffing paused for this place; resume as owner',
    'start_state_unavailable: cannot read or save place starts; reset the breaker as owner',
    'the ledger holds at most {} open tasks',
    "the idea would exceed the task's limit of ordinary notes",
    'task {} has {} notes, which is the most, and a new note replaces none',
    'start_breaker_open: this place reached 24 starts in 10 minutes',
    'maximum {} retained PTYs; close an exited session first',
    'this command is too large to ask the user about', // acp/client.rs: an ACP agent's terminal command too large for the ask card
    "the ledger is full: close or drop tasks first", "the list holds at most {} notes; remove some first", "{} holds at most {} projects", "at most {} roles", "a role has at most {} tags", // ledger.rs, notes.rs, roles.rs, sessions.rs: merge card, role card, Settings > Notes, way menu (ticket 991)
    "a team holds at most {} teammates", // team.rs (ticket 970)
   
    'this conversation\'s record is too large to copy', 'deeper than {} folders; left in place', 'board seen marker limit exceeded', 'board manual card limit exceeded', 'board held drag limit exceeded',
    'at most 64 integration sources', 'search lists 1 to {} sessions', 'too many servers', '{} is larger than 256 KiB; it is not shown here', 'too many watched chat sessions', 'too many watched sessions', 'image over 20 MiB', 'a listing takes at most {} projects', 'import takes 1 to {} conversations',
    'at most {} libraries per page', 'too many pending decisions',
    'body over 8 KB: write it to a file and send the path', 'cache over {} MiB', 'at most {} schedules', '{} would be too large: remove a schedule or shorten a task', 'too many watched pull requests', 'composed input exceeds 64 KiB', '{} secret variable(s) too long for one keychain item', 'too many {}', 'too many project names', 'too many waiting items', 'too many waiting owner items',
    '{} already has {} running sessions in this project; stop one first', 'too many terminals', 'too many requests wait for this machine', 'pin_full: this room has {} pins; unpin one first',
    '{}: at most {} files and {} folders per project', // ticket 1002 (Home chief of staff, Outbox), worktree sharing; nightly 11-21
    "output over {} characters; nothing put in the message box", // plugins.rs: a plugin command's output for the composer
    "too many pending template install cards for this place; answer existing cards first", "too many scheduled runs (limit {})", "too many triggers (limit {})", // templates: install caps
    "OpenRouter overflow cap exceeds limit",
    "invalid team.overflow settings", "overflow_off", "provider_unverified", "overflow_spent", "metered_local_only",
  ],
  'err.h.value': [
    'unexpected --request {}: expected 1',
    'unexpected --request {}: expected {} (or {} to replay)',
    'task next requires --request <n> (positive integer)',
    '--request is only supported on task new, task settle, task staff, task review and task next',
    'unknown bundled portrait', 'only built-in templates can be installed without a Decisions card',
    '{}: expected "balanced", "save", "one-plan", "all-plans" or "quality-boost"', '{}: expected a list of at most {} account pools, each once, like claude:own', // staffing/facts.rs, accounts/billing.rs
    'a task title takes at most {} characters', 'each acceptance condition takes at most {} characters',
    "Codex arguments cannot set hooks; Nunchiro's outward-action check runs as a Codex hook. Keep your own hooks in Codex's config", // sessions/spawn.rs
    "a role note names its role", "a writing role cannot record a review verdict", "a coordinating role cannot record a review verdict", "an ACP role names its agent in agents.toml", "{} is an ACP role with no agent; pick its agent in Settings", "only an ACP role names an agent", "a role id is 1 to 64 of a-z, 0-9, - and _", "a role with id {} already exists", "role tags are lowercase words of at most {} characters", // ledger.rs, notes.rs, roles.rs, sessions.rs: merge card, role card, Settings > Notes, way menu (ticket 991)
    "a SOUL needs at least one line", "a SOUL has at most 16 KB and no control characters", // team/bots.rs (ticket 1168)
    'the index has at most {} KB', 'the index is plain text', 'saved copies are kept 7, 30 or 90 days', 'memory settings: {}', 'no memory line holds "{}"', '{} lines hold "{}"; say more of the one to forget: {}', // team/memory.rs: a bot's Memory tab and the Bots view's Memory group
    "a worktree to hand over must be a real folder, not through a symlink", "what to do with a worktree has at most {} characters and no control characters", // team/bots/first.rs: Hand to a bot
    "a teammate runs Claude, Codex or an ACP agent", "a model or effort is 1 to 100 characters", "a teammate's name has 1 to {} characters and no control characters", "a teammate needs a job: one or two lines on what it is for", "a teammate's job has at most {} characters and no control characters", "a teammate's project must be a real folder, not through a symlink", 'a worktree is handed to the lead of its project', // team.rs (tickets 970, 990)
   
    'a saved machine is already named {}; forget it first or use a link with another label', // machines/share.rs: Add machine from a link
    'invalid resume session id', 'two {} accounts are named "{}"; remove one', 'not an account variable', 'invalid account id', 'env holds variable names only (A-Z, 0-9, _), names only; values stay in your environment', 'the command and its arguments cannot hold control characters',
    'the path names no folder', "the path's folder holds a colon", 'board title must have 1 to 256 bytes; note at most 65536 bytes', 'receipt fields (sha, command, result) need 1 to {} bytes each', 'receipt must be plain text: no control characters', 'board text must be plain: no control characters',
    'the board has no Done column', 'expected 1 to 64 columns', 'integration source path must be absolute', 'invalid or duplicate integration source name', 'search text must be 1 to {} bytes', 'search text needs at least one plain character', 'invalid send text',
    'command: one to 64 non-empty arguments', 'path: 1 to 6 names joined by /, each 1 to 100 bytes, not . or .., no control characters', 'description: one line of 1 to 300 characters', 'query must be 1 to 256 bytes', 'pick a port from 1024 to 65535',
    'a test origin must be http://127.0.0.1:<port>/', 'not auto-allowed: the manifest does not list this file', 'auto-allow is only for cdnjs libraries', 'empty body', 'thread names are 1-40 of a-z, 0-9, - and _',
    'a schedule runs Claude or Codex only', "a schedule's task has 1 to {} characters and no control characters", "a teammate's schedule needs a teammate and a task", 'schedule name is too long or has control characters', 'schedule project must be a real path, not through a symlink', 'schedule time "{}" is not HH:MM', 'schedule date "{}" is not YYYY-MM-DD HH:MM', 'a daily schedule has a time, not a date',
    'hand off to {}: {}', 'hand off to {}: it does not offer that {}', // sessions/handoff.rs: a hand-off's model or level
    'its permission mode exceeds hand-off ceiling', // acp/switch.rs: strict permission ceiling on hand-off release
    'hand off to an ACP agent by name', 'only a hand-off to an ACP agent names an agent', 'hand off to another agent: Claude, Codex or an ACP agent', 'nothing to send', 'label exceeds 256 bytes', 'an instruction cannot start with /, ! or #',
    'start folder is not a managed worktree of this project', 'folder cannot be combined with worktree or resume', 'invalid repository name', 'the repository has no parent folder', 'worktrees_dir must be absolute', 'invalid project',
    'project must be an absolute path of at most {} bytes without NUL', 'duplicate in {}', 'a project is in two groups', '{} is not a folder', 'invalid widget name: use a-z, 0-9, - and _ (up to 64, not starting with - or _)', 'invalid network host "{}"',
    '{}: a Home seat runs with the mode in Settings > Permissions & Approvals and its lock; this argument is not taken', 'shared path "{}" {}', // ticket 1002 (Home chief of staff, Outbox), worktree sharing; nightly 11-21
    "fast mode runs on Opus 5.5 or Fable 5.2; pick one of them first", // sessions/claude_modes.rs (fast mode, ultracode, restart); nightly 11-21
    'project: a full folder path', 'a server named {} is already added for {}; remove it first or pick another name', // extensions.rs: an MCP server added for one project
    "not a \"{}\" value", // plugins.rs: a plugin setting's value
    "the repository is owner/name", "a labeled trigger needs the label", "template reach refused: {}", "routines require the bot part to be checked or already installed", "routines require an installed bot", "skills require the bot part to be checked or already installed", "skills require an installed bot", "template bot.seat chief is only allowed in Home", "connect a GitHub origin remote before installing a GitHub trigger", // schedule/triggers.rs: Add trigger, if the core's check is stricter than the form's
    "cannot read or parse Claude user settings", "invalid Nunchiro executable path for OpenRouter key helper", "invalid OpenRouter model slug", "OpenRouter API key is invalid",
    'request id prefix road-idea: is reserved for plan ideas',
  ],
  'err.h.notFor': [
    'builder already holds an open task seat',
    'unsupported builder agent',
    'Paid overflow requires a new session for each task. Use task staff to start one.',
    'project is pinned to a remote machine; local builder refused',
    'caps_escalation_denied: target session has broader permissions than this project allows ({})',
    'caps_escalation_denied: the permission mode of the target session cannot be read, so it counts as broader than allowed',
    'project requires account {}',
    'only the coordinator of a place or the user may release a task',
    'not a managed worktree of this task\'s project',
    'task next requires a live local builder session',
    'this session cannot take project writer tasks',
    'session belongs to a different project',
    'permission_mode: a Home seat runs with its Home lock; a custom permission mode is not taken', 'permission_mode: an internal no-MCP Codex session runs in Ask mode; a custom permission mode is not taken', // sessions/launch.rs: typed permission_mode refused on locked Home seats and internal no-MCP Codex sessions
    'a sandboxed writer must stay in its checkout', "the replacement exceeds the writer's permissions",
    'not a repository of a PR an agent created or you watch', 'no project here has this GitLab project as its origin', "no config folder for the agent's own account", 'only Claude and Codex have a command to approve', 'this service has no sign-in command', 'this service has no sign-out command', 'merge is only for a PR an agent made or you pinned', 'a shell session has no model picker', "an ACP agent has no model picker here", "an ACP agent's effort is set in the agent",
    'only Claude, Codex, and ACP agents have a permission setting', 'only Claude sessions have a live permission-mode cycle', 'this agent does not support that mode', 'launch-only mode changes are only available on local owner sessions', 'skip permissions is not in this session\'s mode cycle: {}', 'this session\'s mode cycle has no {}', 'Side chat requires Claude, Codex, or an ACP agent', 'ACP Side chat requires macOS Seatbelt read-only enforcement', 'ACP Side chat cannot run read-only when Nunchiro home is inside the project folder', 'an account is only for claude or codex sessions', 'an account is only for claude or codex seats',
    'an ACP agent has no PTY', 'an ACP session takes its agent name only (acp:<name>)', 'an ACP agent has no account; it signs in on its own', 'an ACP agent takes a text prompt or Esc', 'this agent does not offer sign-out',
    '{} is not a script widget', '{} is not a web widget', 'shell sessions have no agent transcript',
    '{} names no page; add page = "<page id>" to its widget.toml and approve it again', '{} is a plugin panel, and a plugin panel has no page', // widgets/web.rs: the web widget bridge's data
    '{} runs read-only under Seatbelt, kept by no earlier start of this core: resume it from the session to switch', // sessions/claude_modes.rs: a model switch of a reattached read-only seat (O2-08 MF-4)
    'this worktree has no setup script to approve', 'setup scripts are off for this project', 'not a worktree Nunchiro made', // ticket 259
    "the chief of staff's seat is not handed off in v1", // ticket 1002 (Home chief of staff, Outbox), worktree sharing; nightly 11-21
    "ultracode is Claude's only", "fast mode is Claude's only", "only Claude and Codex restart", "this session keeps the settings it started with", // sessions/claude_modes.rs (fast mode, ultracode, restart); nightly 11-21
    'your own prompt does not wait for you', 'only a message with words can be attached', 'only one line of words goes back into the box', // sessions/deliver.rs knock, sessions/home.rs ⌘Z put back
    "only a plugin part has a trial run", // approval/mod.rs: Trial run
    "{} coordinates a place; open it with `nunchiro team open`", // ledger/staff.rs: coordinating roles are opened via team open, not staffed on tasks
    "cannot launch a service provider directly as an ACP binary", "provider operations are local to this Mac", "Hermes is not installed; install Hermes or pick Claude Code or Codex for OpenRouter",
  ],
  'err.h.outsideRead': ['automatic answers are off after reading outside content'], // sessions/model_mode.rs: Auto in a resumed ACP chat
  'err.h.modeFirst': ["set this chat's permission mode first: {}"], // acp/switch.rs: a model pick while the seat's permission mode is not in effect
  'err.h.codexAddDir': ['this session was started with --add-dir, and Codex cannot resume a conversation with it; nothing was changed. Start a new session to use another model'], // sessions/claude_modes.rs: a model or effort switch
  'err.h.writerRole': ['unknown or non-writing role "{}"'],
  'err.h.ownModel': ['{} already runs in this conversation on its own model; change it there, or hand off without picking one'], // sessions/handoff.rs
  'err.h.earlierLead': ['This is an earlier conversation of the Lead; resume its last one, or close the Lead first.'], // sessions/start.rs: Continue in History
  'err.h.nothingUndo': ['nothing to undo on this card', 'nothing to undo (up to {} steps)', "no message of another sender is waiting in the agent's box"], // sessions/home.rs: ⌘Z take back
  'err.h.noLimit': ["no usage limit with a reset time ahead is on this session's screen"],
  'err.h.nothingInterrupt': ['nothing to send now'],
  'err.h.signIn': [
    'glab reports no signed-in host',
    'OpenRouter is not connected', 'OpenRouter sign-in could not exchange the authorization code',
    'OpenRouter sign-in state did not match', 'OpenRouter sign-in returned no authorization code',
    'OpenRouter sign-in was denied', 'OpenRouter sign-in callback already handled',
    'OpenRouter sign-in timed out', 'OpenRouter sign-in listener stopped',
    'OpenRouter sign-in returned an unreadable key response', 'OpenRouter sign-in returned an empty API key',
    'the Keychain did not allow reading the OpenRouter key',
    'OpenRouter key answer could not be read', 'OpenRouter key answer had an invalid limit',
    'OpenRouter key answer had an invalid remaining limit', 'OpenRouter key answer had an invalid usage',
    'OpenRouter key answer had an invalid daily usage', 'OpenRouter credits answer could not be read',
    'OpenRouter credits answer had an invalid total', 'OpenRouter credits answer had an invalid usage',
  ],
  'err.h.ghAnswer': ['gh gave no squash message for this PR', 'gh output too large', 'gh output is not a PR', 'gh answered for another PR', 'gh gave no head commit', 'gh output is not a PR list', 'gh output is not JSON', 'gh output has no repository', 'gh failed: {}', 'gh answered something else: {}', 'gh answered something else', 'gh output is not an issue list', 'gh output is not an issue', 'gh answered another issue'], // schedule/github.rs: a GitHub trigger's last fire; pr/issues.rs: the Issues tab
  'err.h.glabAnswer': ['glab failed: {}', 'glab output is not an issue list', 'glab output is not an issue', 'glab answered another issue'], // pr_live.rs, pr/issues.rs: the Issues tab's GitLab source
  'err.h.checkFirst': [
    'builder folder is not clean and landed on the main branch',
    'builder folder is still held by an open or pending-done task',
    'this entry is identical to one in agents.toml and is not approved: press Run check on its row in Settings > Providers (an entry you typed here that matches the file counts as that entry)', 'check the command first', 'the command changed since it was checked; check it again', 'merge needs the confirmed head commit',
  ],
  'err.h.agentStart': [
    '{} was ended by signal {}{}', 'acp agent {}: {}', 'no agent stdin', 'no agent stdout', 'initialize: {}', 'the agent speaks ACP version {}; Nunchiro speaks version {}', 'the agent cannot load a session', 'session start: {}', 'session/new answered no session id', 'the agent closed its output before answering ACP',
    'check folder: {}', 'the agent did not answer {} within {} s', 'the agent closed its output before answering {}', 'a check failed', '--version did not finish: {}', '--version failed ({})', '--version printed nothing',
    '{} --version: probe ended without an answer', '{} --version: {}', 'version probe ended without an answer',
    "the agent's input could not be set up", "session/new answered no session id.", // acp/probe.rs, acp/turn.rs: an ACP agent's check and its test message
    "the agent is not reading its input", // acp/probe.rs: an ACP agent's check, the OS words left out
  ],
  'err.h.inside': [
    'taken seat missing',
    'road unavailable', // ledger/road.rs: the plan's lock was lost to a panic, so only a restart helps
    "ledger unavailable", "notes unavailable", "roles unavailable", "open loops unavailable", // ledger.rs, notes.rs, roles.rs, sessions.rs: merge card, role card, Settings > Notes, way menu (ticket 991)
    "team store unavailable", // team.rs (ticket 970)
    'team unavailable', // team.rs: Locate moves a project's teammates (ticket 1040)
    'memory search unavailable', // chat/recall.rs: the search index's lock (Forget on a bot's Memory tab)
   
    'sha256 does not match the bytes received', 'theme fetcher unavailable', 'update list unavailable', 'sign-in list unavailable', 'account registry unavailable', 'session registry unavailable', 'the entry did not round-trip through agents.toml', 'Stop store unavailable', 'session list unavailable', 'chat store unavailable', 'chat source unavailable', 'transcript source unavailable', 'chat unavailable',
    'sessions unavailable', 'cache unavailable', 'browser broker unavailable', 'clone list unavailable', 'room cache unavailable', 'room pins unavailable', 'token store unavailable', 'widget state unavailable', 'widget act state unavailable', 'version probe thread: {}',
    "test results unavailable", "plugin runs unavailable", // acp/turn.rs, plugins.rs
    "triggers unavailable", // schedule/triggers.rs
    "plugin installs unavailable", // plugins_online.rs: Browse plugins > Install
    "bot skill store unavailable", // team/bot_skills.rs: bot skill store lock
    "OpenRouter sign-in state unavailable", "could not generate random sign-in state",
    "OpenRouter sign-in could not encode exchange request", "could not encode OpenRouter settings",
    "OpenRouter Keychain unavailable",
  ],
  'err.h.io': [
    'could not save {}: {}', 'could not save {} ({}) or restore it ({})',
    "the folder's log cannot be read whole; nothing was removed", 'over 200 commits are on no branch, too many to show; make a branch for them first; nothing was removed', // worktree_clean/trunk.rs
    'room: {}', // sessions/locate.rs: Locate could not move the project's room folder (ticket 1040)
    "the goal was not sent: {}", // sessions.rs: the goal card (Home view)
    "the {} was not recorded: {}", // ledger.rs, notes.rs, roles.rs, sessions.rs: merge card, role card, Settings > Notes, way menu (ticket 991)
    'account folder: {}', 'could not make {}: {}', 'logout status: {}', 'account trash: {}', 'account remove: {}', 'agents.toml: {}', '{} could not be saved: {}', '{} is unreadable: {}', 'could not save the library: {}', 'worktree start failed: {}', 'worktree metadata failed: {}; inspect {}',
    'the home\'s path cannot be named to the keychain', 'secrets not encoded', 'could not run curl: {}',
    'could not resolve local skill directory: {}', 'could not inspect local skill directory: {}', 'could not read local skill directory', 'could not read local skill symlink: {}', 'could not disable global symlink: {}', 'could not move global skill to backup: {}', 'could not remove skill file: {}', 'could not recreate global skills folder: {}', 'could not restore global skill symlink: {}', 'could not restore global skill directory: {}', // team/bot_skills.rs: local skill filesystem I/O
    'could not bind loopback OpenRouter sign-in listener', 'could not read OpenRouter sign-in listener port',
    'could not create OpenRouter provider folder', 'could not inspect OpenRouter provider folder',
    'could not remove stray auth.json from OpenRouter Codex folder',
    'the Keychain is unavailable for storing the OpenRouter key',
    'portrait write: {}', // team/face.rs: the earlier portrait cannot go back into its place
    'the earlier portrait of this bot cannot be checked, so nothing was changed: {} cannot be read ({})', // team/face.rs: a new portrait while files of an unfinished replacement cannot be read
  ],
  'err.h.leadUnread': ["The project's Lead could not be read. The card is still waiting; try again."],
  'err.h.mergeLead': ['No lead or live coordinator can merge task {}. Choose Lead from this session in the project, then approve again.'],
  'err.h.changed': [
    'take changed during delivery',
    'session, roles or account files changed during take; retry with the same --request number',
    'the Lead that released this task no longer runs or no longer leads this project; release it again',
    'task closed during hand-off', 'task changed during hand-off; try again', 'seat permissions tightened during hand-off; try again',
    'writer disappeared', 'the task or writer changed; try again',
    "nothing to undo: this bot's first chat is over", // team/bots/first.rs: Undo on the SOUL card after the first chat ended
    "Codex was not asked whether it runs Nunchiro's outward-action check before this restart; switch again", "this Codex start changed after Codex was asked whether it runs Nunchiro's outward-action check, or it was never asked; start it again", // sessions/claude_modes.rs, sessions/spawn.rs: a Codex start or switch whose hook answer is stale
    "{} has another leader or none now: the goal was not sent", // sessions.rs: the goal card (Home view)
    "task {} is closed; nothing is kept from a closed task", "this task has no merge card: a lesson is kept from its card", "task {} is closed; there is nothing to merge", // ledger.rs, notes.rs, roles.rs, sessions.rs: merge card, role card, Settings > Notes, way menu (ticket 991)
    'account folder changed during the remove; nothing was removed', 'could not save the library: its stored file was removed meanwhile', 'card changed', 'board item not found', 'review brief delivery is pending', 'review requires an acknowledged brief for the current revision', 'template changed after this card was shown; stage a new install card', 'git origin remote changed after this card was shown; stage a new install card', 'fork message changed; select it again', 'chat changed while reading', 'transcript identity changed during read', 'the agent command changed since this start was prepared; start it again',
    'the folder or its branch moved since the list; nothing was removed', 'the folder has a commit that is on no branch; nothing was removed', // worktree_clean/trunk.rs
    'the branch changed while the worktree was made; try again', 'the worktree folder is there again; nothing was removed', 'handoff target changed; try again', 'this card offers another fix', 'the session changed before the restart; try again', 'act grant changed before the send; nothing sent', 'widget changed since the confirm; nothing sent (review {} again)', 'widget changed',
    'setup script changed since it was shown; review it again', // ticket 259
    'it is already sending: only Undo answers it now', // ticket 1002 (Home chief of staff, Outbox), worktree sharing; nightly 11-21
    'the schedule was removed while it waited for memory', // schedule/mod.rs: a held scheduled run whose schedule left meanwhile
    'the message is not attached', "the agent's box is not empty: nothing was written", // sessions/deliver.rs knock, sessions/home.rs ⌘Z put back
    "plugin {} is off", // plugins.rs: a plugin turned off since the palette listed its command
    'that saved copy is gone', 'no bot {}', // team/memory.rs, team.rs: Undo on a copy that expired, a bot removed while its Memory tab was open
    'the open chat changed', 'The bot changed projects ({} -> {}).', 'the coordinator changed', // team.rs, team/turnover.rs: bot moved or its chat/coordinator changed mid-open or handover
    'roles changed during release; retry', 'task {} is in owner custody; release refused', 'task {} is deferred (Not now) on the project road', // ledger/next.rs: Board Make ready when roles or card state changed
  ],
  // Ticket 259: the owner's cleanup script refused a remove; the worktree stays.
  // sessions.rs teammate_removed: the window's Remove teammate; the core's sentence under Details names what is left.
  'err.h.teamLeft': ['The teammate is removed, but {}.'],
  'err.h.outboxOpen': ['it did not open, the card stays: {}'], // ticket 1002: Open on an Outbox card, mail app or Calendar
  'err.h.cleanup': ['cleanup script did not finish in {} s; the worktree is kept', 'cleanup script failed (exit {}); the worktree is kept', 'cleanup script ended without an exit code; the worktree is kept'],
  'err.h.setAside': ['git set changes aside in this folder for a merge or rebase that is not finished; finish or abort it there; nothing was removed'], // worktree_clean/trunk.rs
  'err.h.widgetBad': [
    'unsafe path or symlink: {}', 'non-UTF-8 path', 'unsafe approval path', 'widget folder nesting exceeds limit', 'widget folder has too many files', 'widget folder is too large', 'non-UTF-8 file name', 'approval folder metadata exceeds limit', 'approval subject contains a symlink or special file', 'page {} data is invalid', '{} must not be a hard link',
    'widget.toml is too large', 'invalid widget.toml: {}', 'unsupported widget.toml version {}', 'command has a hidden, control or bidi character (U+{}) the sheet cannot show', 'script needs a non-empty `command` and no `entry`', 'web needs `entry` inside its folder and no `command`', 'kind must be script, web or integration',
    'command path "{}" is outside the widget folder; name a file in the folder, or as the program a binary in {}', 'interval must be 1..=86400 seconds and only for commands', 'permissions must include read', 'author must not contain hidden, control or bidi characters', '[act] is only for script widgets whose permissions include act',
    '[act] needs exactly one of session = "<label>" or start = "claude"|"codex"', 'read is only for script widgets', 'page is only for web widgets', 'read lists at most {} paths', 'invalid read path "{}": use ~, ~/<path> or an absolute path, without . or .. parts', 'program name "{}" must be ASCII (after case folding) so the sheet shows which program runs', 'inline script ({}) for {} is refused; put the script in a file in the widget folder',
    'invalid integration source name', 'missing widget.toml', 'widget.toml is not UTF-8', '{} does not declare "{}" permission', 'integration source manifest kind must be integration', 'entry {} is missing', 'entry over {} MiB', 'entry is not UTF-8',
    'cache is a symlink', 'non-UTF-8 sandbox path', 'invalid sandbox path', 'sandbox could not count processes', 'sandbox spawn: {}', 'missing stdout', 'missing stderr', 'sandbox could not stop the run', 'stdout reader failed', 'stderr reader failed', 'sandbox output cap exceeded', 'sandbox command failed: {}', 'cache parent missing', 'sandbox self-check: nc missing', 'sandbox self-check allowed a denied write', 'sandbox self-check failed: {}', 'sandbox environment key {} not allowed', 'runner unavailable',
    "answered \"{}\", not {{}}", // plugins.rs: a plugin check's trial answer in a shape the core does not read
  ],
  'err.h.machineFail': ['remote reply exceeds 8 MiB limit', 'machine {}: SSH {}', '{} sent no ed25519 host key', 'machine {}: SSH {}: {}', 'ssh failed: {}', 'the relay did not start with a valid hello', '{} discovery failed: {}', 'command timed out after {} ms'],
  'err.h.actRefused': [
    'act text contains an invisible, bidi or control character (U+{}); nothing sent', 'act text stacks more than {} combining marks on one character; nothing sent', 'act text has a joiner or variation selector run that follows no visible character; nothing sent', 'the table hides rows past {}; act sends only rows it shows', 'the table hides columns past {}; act needs output it shows whole',
    'invalid [act] template: {}', 'invalid [act] template: `{}`', 'act needs rows that are JSON objects', 'this row has no field {}', 'field {} is a number the table shows differently; print it as a string', 'field {} is not a string, number or boolean', 'field {} contains a newline', 'no session named {}', '{} sessions named {}',
    '{} has no [act] in widget.toml', 'act needs the placement\'s session for its project', 'act needs JSON array output', 'session {} is a shell; act sends only to Claude or Codex sessions', '{} has no [act] target', 'the page was framed without act; nothing sent (reload {})', 'act target is one of session = <label> or start = claude|codex', 'one act per second; nothing sent',
    'act text is empty; nothing sent', 'act text over {} characters; nothing sent', 'act text contains a control character (U+{}); nothing sent', 'act text contains a space other than U+0020 (U+{}); nothing sent', 'act text has more than 2 spaces in a row; nothing sent',
  ],
  'err.h.ownSignin': ["the agent's own account signs in only in a terminal; browser sign-in is for added accounts", "only the agent's own account signs in through this step"],
  'err.h.groupNameSecret': ['Choose a name without a password or key.'], // team/groups.rs: the name of an own group or a renamed one
  // ledger/road.rs `legacy`: writing the old roadmap or approving a legacy roadmap card once the Board has a road.
  'err.h.roadHistory': ['the old roadmap is history, use task road show'],
  'err.h.roadFile': [
    'invalid roads directory', 'road: {}',
    'project road has damaged plan files (.aside); repair before taking or releasing tasks',
    'project road file {} is unreadable, damaged or unsupported',
    'project road primary file is missing while recovery copy exists; repair first',
    'project road needs repair after move; run task road show first',
  ],
  'err.h.roadProject': ['ambiguous project for this worktree'], // sessions/worktrees.rs: worktrees.json names two projects for one folder, or none
  'err.h.worktreeTask': ['this worktree belongs to open task {} ({})'], // ledger/item_ops.rs, writers.rs: task assign in another open task's worktree
  'err.h.signOutFail': ['the agent did not finish signing out', 'the agent could not sign out'],
  'err.h.gitOld': ['git: version {} is too old to read safely; git 2.31 or later is needed'],
  'err.h.homeFolder': ['an ACP agent cannot run in your home folder itself; pick a project folder'],
  'err.h.boardCycle': ['waits_on would make a cycle', 'undo would make a waits_on cycle'],
  'err.h.notText': ['{} is not UTF-8 text', 'not a file'],
  'err.h.onMac': ['answer this on the Mac'],
  'err.h.riskyCard': ['risky: allow it in the decision card (focus, then Enter)'],
  'err.h.shellPath': ['no PATH in the shell output', 'the shell printed an empty PATH'],
  'err.h.answerDecisions': ['a request you have not seen is pending: answer it in the Decisions widget, then try again'],
  'err.g.notApproved': ['review it in the permission sheet to approve it', 'needs approval: {}', 'needs approval: integration source changed during check'],
  'err.g.answerTerminal': ['no verified allow-once screen option', 'confirmation_required: option changes user settings'],
  'err.c.notReady': ['the terminal output is behind: the footer cannot be trusted; mode not confirmed', 'the footer did not change; mode not changed', 'did not reach {} in a full cycle'],
  // The same wording is an agent's program (acp/add.rs, acp/probe.rs, approval/command.rs) and an extension file (extensions.rs): the file line fits both.
  'err.missing': ["{} was not found.", '{} was not found', "{}'s folder is gone; resume it from the session"],
  'err.session': ['Side chat parent is not running', 'session has no live replay after restart'],
  'err.git': [
    'git: the read timed out', 'git {}: the listing is too long to read safely', 'git: submodules nested too deep to read safely', 'git: too many filters configured to switch off safely', 'git: the folder configures a merge driver', 'git {}: {}', 'origin/HEAD is not on origin',
    'checkout key lookup timed out', 'read-only checkout discovery timed out', 'read-only checkout discovery timed out: {}',
  ],
  'err.g.notGit': ['not a git top level'],
  'err.g.diffNoBase': ['no changes to show'],
  'library.skill_changed': ['skill_changed'],
  'library.config_changed': ['config_changed'],
  'settings.err.changed': ['setting_changed'],
  'autoUse.max': ['Auto can use at most {} accounts.'],
  'library.config_reason_invalid': ['config_reason_invalid'],
  'library.model_id_invalid': ['model_id_invalid'],
  'library.model_harness_invalid': ['model_harness_invalid'],
  'library.model_role_unknown': ['model_role_unknown'],
  'library.model_not_agent_seat': ['model_not_agent_seat'],
  'library.openrouter_metadata_failed': ['openrouter_response_too_large', 'openrouter_invalid_json', 'openrouter_missing_data', 'OpenRouter model list answered HTTP {}'],
  'err.g.themeGone': ['not a valid theme file: {}'],
  'err.g.themeNet': ['the theme index is not UTF-8', 'the theme index lists no themes', 'the theme index has no licence for "{}"'],
};
// `err.git` is an existing line with its own next step.
const TODO: Record<string, Key> = { 'err.git': 'err.git.todo', 'err.missing': 'err.missing.todo', 'err.session': 'err.session.todo' };

export const GROUP_ROWS: [RegExp, Key, Key?][] = Object.entries(GROUPS)
  .filter(([, t]) => t.length)
  .map(([key, templates]) => row(key as Key, templates, TODO[key]));

// Staffing returns structured refusals through RouteRefusal.
GROUP_ROWS.unshift(row('library.independent', ['same_maker', 'Sign in to a second provider and trust this folder, or turn off "Reviewer from another maker" in Settings > Projects > Lead and rules.']));
// Constants of the core's accounts/auto.rs; its tests hold the wording.
GROUP_ROWS.unshift(row('autoUse.incomplete', ['account_list_incomplete']), row('autoUse.offRefusal', ['auto_off', 'No account is on for Auto. Turn one on in Settings > Staffing.']));
// Older cores returned only the code.
GROUP_ROWS.unshift(row('err.h.skillSession', ['skill_scope_invalid']));
