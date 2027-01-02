# Nunchiro CLI reference

`nunchiro` talks to the local Nunchiro core over a unix socket in `NUNCHIRO_HOME` (default `~/.nunchiro`; a debug build: `nunchiro-home` beside its binary;
must be absolute). The first command starts the core if it is not running. Replies are one line of JSON unless noted;
errors go to stderr with exit code 1.

Inside a Nunchiro session the environment carries `NUNCHIRO_HOME`, `NUNCHIRO_SESSION` and `NUNCHIRO_TOKEN`, which
names the calling session (send logs show it as the sender). As in tmux and herdr, every command works from inside a
session too, agent or plain shell: sessions in any project (`session close` only on itself and the sessions it started), `serve stop`, `serve restart`, `layout`, worktrees. Exactly
two actions stay the owner's: approving a widget or integration source (`widget allow`) and turning on the verified-yes
option (`permission-answers on`). From inside a session these do nothing but put one waiting item in the Nunchiro
window for the owner's click, and print `waiting for the owner in the Nunchiro window` (exit 0). Removing
`NUNCHIRO_TOKEN` changes nothing: the core checks the calling process, not the environment. Answering dialogs and
permission prompts also stays the user's (see `agent send-keys`). Outside every session the commands act as the owner.

`scripts/check-cli-docs.sh` fails when a command in `nunchiro --help` has no `###` entry here, or an entry has no
command. An entry marked a pending marker documents a command that `--help` does not list yet.

## Sessions

### `nunchiro serve [stop [--yes]]`
Runs the core in the foreground (`serve`), or stops it (`serve stop`, the full quit). Stopping ends every agent and every
session holder in this data folder, found by socket scan, not only those the core knows.
From a terminal, `serve stop` asks once and lists what it ends; scripts (no tty) and `--yes` skip the question.
The `exit` request (the core leaves its agents running, as `serve restart` does) is the owner's only: a session's is
refused with `operation not granted` (V2-1b): the `exit` request is refused to sessions. A core started inside a
Nunchiro session (a holder's descendant, e.g. by a CLI call there when no core runs) cannot reattach holders until that
CLI has exited; the next reattach retry then attaches them.
Ticket 575: at start, once it holds the core lock and before any other work, the core runs the user's `$SHELL` once as a
login interactive shell (`-ilc`, no controlling terminal, 3 s limit) and reads its `PATH`. The core keeps its own `PATH` first, in its order, and appends the login entries it lacks (so a terminal or test start keeps its own tool priority, and a Finder start still gains the user's folders). Relative login entries (`.`, `bin`, empty) are dropped: they would resolve in a project folder. First-run
detection, Settings > Accounts, version probes and every agent the core starts then use it. An app opened from Finder
gets only `/usr/bin:/bin:/usr/sbin:/sbin`, so without this step `claude` and `codex` in `~/.local/bin` or
`/opt/homebrew/bin` showed as "Not installed" until `nunchiro serve restart` ran from a shell. When the shell fails, prints
no `PATH` or takes over 3 s (the shell and its children are then killed), the core keeps its own `PATH` and adds `~/.local/bin`, `/opt/homebrew/bin`,
`/opt/homebrew/sbin` and `/usr/local/bin`. `core.log` gets one `login PATH (...)` line with the result (the `PATH` only).
`NUNCHIRO_LOGIN_PATH=off` in the core's environment skips the step. A shell rc file can test `NUNCHIRO_LOGIN_PATH_PROBE`
to take a fast path. Agents already running keep the `PATH` they started with.
Agents survive a core that exits any other way (a crash, `kill`, `serve restart`): each runs in its own holder process
(`nunchiro hold`), and the next core reattaches it with its scrollback, label, grants and session token.

### `nunchiro serve update`
Run by the app at each page load (F24). Prints `current`, `replaced` (a core older than this RC-stamped binary was
swapped through the `exit` path) or `kept` (the old core stays because the swap would lose work). A binary replaces
only an earlier build of itself: the core's recorded executable must be this same file, so an RC CLI run by hand never
touches the owner's core. An earlier build has a lower build stamp, or (ticket 1082) another git commit than this
binary (`core.start.json` `commit`); two stamps that make this binary the lower one are a downgrade and replace nothing. An RC-stamped binary also
refuses `serve update` and `serve restart` when its home is the owner's `.nunchiro`. Run them from a Nunchiro terminal,
where a session gets the core's own home.

A swap is blocked by a running ACP chat, a non-empty send queue, a holder below this binary's protocol floor, a running
account sign-in or a sandbox run. The core decides that under its registry lock (`exit_if_idle`, owner only). A core
from before that request is judged from what it left on disk (`sessions.json`, `.signin-logins`, `.sandbox-runs`), with
a moment between the read and the exit.

What a swap leaves running: every terminal and agent in a holder, its scrollback and its pending decisions. `serve
restart` and the plain `exit` request have no blockers: they end ACP chats, sign-ins and sandbox runs, and cancel queued
sends. Both wait up to 40 s for the old core to wind down (a blocked hook or a worktree removal can hold it that long).

### `nunchiro serve status [--json]`
Prints `{"core": <bool>, "holders": [{"socket", "session", "orphaned"}], "record": {"days", "restarts"},
"low_memory_kills_7d": <n>}`: whether a core runs, and every live session holder in this data folder with the session
that records it. A holder is `orphaned` when no core runs or no session record names it (an unknown holder, which a core
never adopts). `low_memory_kills_7d` counts the low-memory kills macOS reported in the last 7 days (its JetsamEvent
reports; `null` when they cannot be listed). Never starts a core.

`record` is the delivery record of the last 30 days (`record.json` in the data folder, counts only, never message
text): `days` maps each local date to `delivered` (queued prompts that reached the agent with their Enter: `agent prompt`,
other senders' lines, and composer sends the core queued; keys, text without Enter, card answers and model switches are
no prompt, and the window's own composer writes that go straight to the terminal have no queue row and are not
counted), `resent` (of those, prompts the core sent again by itself after a dropped Enter) and `person` (prompts that
needed a person, once each: his own Enter in the terminal may have sent one, he canceled one after a dropped Enter, or the core
gave one up); `restarts` lists each core start that found agents the last core ran, with `at_ms`, `before` (those
agents) and `after` (those that came back), and `lost` names the agents a restart counted lost (by process id and start
time) so a later start does not count them again. A missing record reads as empty; an unreadable one is moved to
`record.broken-<time>.json` (at most 5 kept) and a new one starts; the record never stops a delivery or a start.

On a terminal, without `--json`, the same is printed as text: a line per day and a line per restart. Piped, it prints
the JSON as before.

### `nunchiro serve restart`
Asks the core to exit without ending any agent, waits for its lock, starts a new one, which reattaches every live
session (the same agent pids and session ids; the agents' `nunchiro` calls keep working). From inside a session it
prints `restarting the core; agents keep running` and a helper that has left the session (a session of its own) finishes
the restart as the owner (with `core.token`). That
new core starts from the old core's own executable and the environment it was started with (recorded at each core
start in `$NUNCHIRO_HOME/core.start.json`, owner-only), not from the asking session's environment, so a variable set in
that shell (a venv, a proxy, `CLAUDE_CONFIG_DIR`) does not reach the new core or later sessions. If the recorded
executable is gone (an upgrade moved or rebuilt it), the asking binary is used with the recorded environment. If the
record itself is missing or unreadable, the asking binary and environment are used. If core.start.json is gone and an
agent on an account restarts the core, 'Your own' sessions start without the owner's API keys (`ANTHROPIC_API_KEY` etc.)
until the core is started again from a terminal or the window. `DYLD_*` variables never reach a core.

### `nunchiro update status`
Ticket 1082: the installed `Nunchiro.app` updates itself from an update folder, keeping every session. The owner sets the
folder in Settings > About; the app writes it to `$NUNCHIRO_HOME/update-source` (one line; no file or an empty one is off).
The folder holds a built `Nunchiro.app` and `nunchiro-build.json` beside it:
`{"commit": "<git sha>", "built": "<RFC 3339 time>", "sha256": {"nunchiro": "<hex>", "nunchiro-app": "<hex>"}}`, where
`sha256` names every file in `Nunchiro.app/Contents/MacOS`. Prints
`{"state": "off" | "none" | "ready" | "refused", "source", "commit", "built", "reason"}`: `ready` is a stamp whose hashes
match the bundle and whose commit is later than this build's on the update repository's main first-parent line, the same
check `update install` makes. To judge that it fetches main over the network (with gh's GitHub sign-in) into
`.nunchiro-update/` beside the installed bundle and keeps the last lasting verdict there, so the same pair of commits is
not fetched again. An older or off-main build, or one that cannot be judged now (offline, no sign-in, a build with no
update repository), is `none` with the reason. Refused, with the reason: a folder or bundle that is a symlink, not owned
by you, or writable by group or others; a bundle id other than `dev.nunchiro.app`; a hash that does not match; a build
that is not an installed `Nunchiro.app` (the isolated test build keeps its own home and never updates). Changes nothing
else. Like `update install`, it refuses to run with a session token (`NUNCHIRO_TOKEN`): it is for the owner.

### `nunchiro update install [--archive <file>]`
Copies the ready bundle beside the installed one (`.nunchiro-update/new`), checks the copy again (hashes, bundle id,
`codesign -v`), moves the installed bundle to `.nunchiro-update/backup` and the copy into its place, then runs the new
bundle's `serve update`: the core is replaced and every session stays in its holder. It then checks that the running core
is the new commit and that every session that ran before still runs. When any step fails, the backup goes back, the
previous build's core takes over again, and the reason is printed. A core kept because the swap would lose work (see
`serve update`) is such a failure. Prints `replaced` or `current`. The app's Install and restart is this command, then a
relaunch; run by hand, the window keeps the old app until it is reopened. Ticket 1107: `--archive <file>` (an absolute
path) takes the build from the official release's signed feed instead of the folder: the app has verified the archive's
signature and version and passes it here. It must hold only `Nunchiro.app` and `nunchiro-build.json`; it is unpacked
into `.nunchiro-update/feed` (removed afterwards) and then checked and installed exactly as a folder build.

### `nunchiro session start --kind claude|codex|shell --project <dir> [--worktree] [--label <text>] [--model <m>] [--effort <level>] [--resume <id>] [--account <label>] [--no-mcp] [--skill <name>]... [--mcp <name>]... [--hat <bot-id>] [--env <KEY=VALUE>]... [-- <args>...]`
### `nunchiro session start --agent acp:<name> --project <dir> [--worktree] [--label <text>] [--model <m>] [--effort <level>] [--resume <id>] [--no-mcp]`
Use `--skill <name>` once per allowed bundle. A scoped worker reads its pinned copies with `nunchiro skill get`.
Claude keeps the owner's settings and hooks. Codex uses the seat's existing private home.
Managed Antigravity uses a private profile where supported. File-token profiles show `Scoped: partly` and use the catalog.

For Claude, `--mcp <name>` selects a local stdio server from `library/mcp.json` in the data folder.
For example, `{"docs":{"command":"/opt/tools/docs","read_only":true,"env":{"DOCS_KEY":{"env":"DOCS_KEY"}}}}`.
Use `{"keychain":"DOCS_KEY"}` for a name in the installation's Keychain start environment.
Omit literal credentials. Only servers declared read-only can be selected for a non-writing seat.

Use `--hat <bot-id>` for a fresh worker with an approved project bot's role. To opt in, the owner places
`delegation.json` beside the bot's `SOUL.md` with `enabled` set to true, `install` and `project` set to the canonical
data folder and project paths, and `soul_ack` set to the lowercase SHA-256 digest of the exact file bytes.
Review each change before updating the digest. Missing approval disables delegation.
A worker with `--hat` has the skills of that bot only and never those of its role (see `role list`), also after a
restart, a hand-over or a change of account.

Starts a session in `<dir>` (default: the current directory) and prints it. If the session fails immediately on start
(for example, the chosen agent CLI is not installed or not on `PATH`), the command prints the failed session JSON with
provider-specific install/recovery guidance and exits non-zero. A resume, a start with `--no-mcp`, `--skill`, `--mcp`,
`--hat` or arguments after `--`, and a start from inside a session print the error only and leave no session.
`--worktree` runs it in a new git worktree.
`--no-mcp` starts the seat without the owner's MCP servers (for example, so browser access can run when a private
connector or server is configured); ACP runtimes without proved MCP isolation refuse `--no-mcp` explicitly.
`--account` runs a Claude or Codex session on the account with that name (see `account list`; default: the account
checked in the status bar, else "Your own"; `--account ""` names "Your own"),
fixed for the session's life; an unknown name is refused with `unknown account "<label>" for <agent>; see nunchiro
account list` and no session starts. A resumed conversation keeps the account it ran on. Run from inside a session, the new session takes its place's account, else your default account (the status bar's pick, ticket 1126), else the caller's; `--account` may name the caller's own, the place's or your default (a team lead any registered account when `account leads-any` is on); the owner picks any.
When you resume the conversation of a Lead in your own terminal, the new session stays the Lead. Over a link to another
Mac this needs Full access there. Options after `--` can make another conversation of it, so a resume of a Lead with them
is refused, as is one by an agent. A conversation that the Lead had before `/clear` is refused until you close the Lead.
Everything after `--` goes to the agent unchanged. For `shell`, the first word after `--` is the program.
Run from inside a session, `session start` and `agent start` never start a Claude, Codex or ACP session on the same Mac
above the permission mode of the calling session or of a session above that one (manual, then accept edits, auto and full access; plan, a mode that is not
known, and start arguments that contradict each other count as manual). An argument above it is refused with `caps_escalation_denied: --permission-mode auto is above your
own mode, manual. Name manual, or leave the mode out.` Without a mode, the new session starts in the lower of its own
setting and those modes. After `--` the arguments are a prompt and may name any flag; a prompt without `--` that names a
bypass flag is refused. When one of those sessions goes to a lower mode while the start is prepared, the new session
starts in the lower mode and is not refused. A resume or a replacement of the new session stays under the same sessions.
Starts on another machine are not held to this rule.
`--env KEY=VALUE` (repeatable, split at the first `=`) sets a variable in the new agent's environment for this start
only; a restart or switch does not carry it, and it is never stored. The CLI refuses a name given twice. The core
refuses the whole start when a name is not letters, digits and `_` (not starting with a digit), is not on the allow
list, or would carry a secret (ticket 595; any case):
- allowed: names starting with `TASK_` or `LANE_` (task context a lead hands a worker) or `CLAUDE_CODE_EXPERIMENTAL_`
  (Claude Code's feature flags), and `RUST_LOG`,
  `RUST_BACKTRACE`, `NO_COLOR`, `FORCE_COLOR`, `CI`, `TZ`, `LANG`, `LC_ALL`;
- refused as a secret, even with an allowed prefix: any name containing `TOKEN`, `SECRET`, `KEY`, `PASSWORD`,
  `CREDENTIAL` or `AUTH`, plus the start-secret names such as `PGPASSWORD` and `DATABASE_URL`.

Any other name is refused with `--env <name>: not on the allow list (...); pass task context as a TASK_ name, or ask
the owner to add the name (docs/cli.md)`. So the agents' own variables, loaders, proxies, `PATH`, `HOME` and
`NUNCHIRO_*` cannot be set this way. To add a name, the owner files a ticket; the list is `check_start_env` in
`crates/nunchiro-core/src/sessions.rs`.

At most 64 values, each at most 4096 bytes. Pass secrets through the agent's own login instead. An ACP agent
(`--agent acp:<name>`) does not take `--env` yet: the start is refused; its environment is the `env` list in
`agents.toml`.
Claude sessions also get the Nunchiro skill through `--plugin-dir` (see "Skill" below).
`--agent acp:<name>` starts the ACP agent `<name>` of `$NUNCHIRO_HOME/agents.toml` (`[[agent]]` tables of `name`,
`command` (an absolute path), `args` and `env`, the names of the variables it may see; never values). It starts only
once a person approved that entry as it is now (any edit asks again; a session or the agent CLI cannot approve), sees
only the env names listed, and runs with no PTY as a child of the core: it ends with the core and comes back stopped,
resumable with `--resume <id>` only when the agent declared `loadSession`. Its requests to you (permissions,
elicitations) wait in the queue as allow once or reject once; Esc (`send-keys esc`) cancels its turn. Its file
requests stay in the project and never reach `~/.claude`, `~/.codex` or `$NUNCHIRO_HOME`; your home folder itself cannot be
its project. A Claude ACP entry
is refused unless its env names include `ANTHROPIC_API_KEY` or a cloud credential set; no `--account` or `-- <args>`.
`--model` and `--effort` (from the owner or from inside a session alike) are set once the agent lists its options,
model first: a value the agent does not list leaves the agent's own and says so in the session's chat ("The model
<m> was not set ..."); the session still starts.

### `nunchiro session open --project <dir> -- <command>`
Starts a `shell` session running `<command>`. Same reply as `session start`.

### `nunchiro session list`
All sessions with `id`, `kind`, `label`, `state`, `completion_seq`, `pending` items and the send log, plus `parent` for a
session another session started.

### `nunchiro session read <id> [--after <cursor>]`
Terminal output as a JSON byte replay from `<cursor>` (default 0). Use `agent read` for text. From inside a session, the
read carries the note about outside content, as `agent read` does.
After a core restart a stopped session returns the output saved when it stopped (at most 1 MiB, `truncated` when older
output was dropped); a session closed or never stopped cleanly has none. That saved file
(`$NUNCHIRO_HOME/scrollback/<id>`, owner-only 0600) is raw terminal output, unredacted, including anything a Shell
session printed (a `cat .env`); it is kept until the session is closed.

### `nunchiro session send-text <id> <text>`
Writes `<text>` to the session's terminal exactly as given. No Enter is added. For an ACP agent, one `send-text` is one whole prompt; no Enter is needed (a lone ESC stops a running turn). Slash commands follow the rule under
`agent prompt`. While a new agent session is still starting (its input box not drawn yet, when Claude drops typed
keys) the command waits until it is ready, as the window's composer holds a first message (ticket 1025). A start
question on its screen (folder trust, imports) is answered with `send-keys`, not with text: `send-text` holds the text
until the question is answered and the input box is ready, then sends it. If the question is still up after 150 s, it
fails with "not sent: ... start question", and types nothing. A question after the session is ready (a permission
prompt) takes the text at once.

### `nunchiro session send-keys <id> <key>...`
Sends keys such as `enter`, `esc`, `down`, `up`, or a choice's number `0` to `9` (`send-keys <id> 1 enter`). On an ACP agent, `esc` or `ctrl+c` stops a running turn, and `enter` right after `send-text` acknowledges the prompt without sending a second one.
The owner CLI sends no `seen` ids (`session send-keys` has no `--seen`), so it cannot use the Esc gate to dismiss a dialog; the owner answers the dialog by hand (ticket 123, Owner CLI behaviour).

### `nunchiro session close <id>`
Ends the session. Takes the session id (agent commands also accept a label). From inside a session it closes only
that session and the sessions it started; any other session is refused with `a session closes only itself and the
sessions it started` and stays open (ticket 286 r6). Outside every session it closes any session.

### `nunchiro session label <id> <label>`
Renames the session. Labels show in the session list and the queue; agent commands accept a label wherever an id is expected.

### `nunchiro session resize <id> <cols> <rows>`
Resizes the terminal.

### `nunchiro snapshot --json`
Every session with its state, `completion_seq` and pending items.

### `nunchiro diagnose [--summary]`
Writes a local bundle to `$NUNCHIRO_HOME/diagnose/<UTC timestamp>/` (folder 0700, files 0600) and prints its path.
Nothing is uploaded; it reads files only and works with the core stopped. The bundle holds `versions.json` (Nunchiro,
Claude, Codex, OS), `settings.json` (known keys only; unknown keys and token-like values are dropped, named in
`dropped`; the security settings `life.reach`, `browser.agent_default`, `home.chief_mode` and `agents.permission` show
their value, or `unknown` with a `warning:` line when the stored value is not one the settings save takes), `core.log.tail` (the last 200 lines or 64 KiB of `logs/core.log`, redacted again), `snapshot.json`
(id, kind, state, project, cwd, label and pending count per session; no transcript, scrollback or tokens) and
`status.json` (state files, including a set-aside one, and whether each holder process is alive). Redaction matches
known secret shapes and registered tokens, so read the bundle before sharing it.

With `--summary`, prints a compact closed-schema plain-text summary to stdout without writing anything to disk,
opening any socket, or starting the core: UTC timestamp, sanitized tool/OS versions, passive socket/log presence,
allow-listed state counts (sessions, holders, state files, configured machines), and closed-enum `core.log`
line/error-category counts (zero free-form log lines, session titles, prompts, file paths, or tokens).

### `nunchiro export <file>`
Writes your own data to one new JSON file (0600; an existing file is never written over): the sessions and their names,
the tree of projects and the layout, schedules, the rules in force (`ledger.json`), the closed tasks that the Board let go (`task-archive.jsonl`), accepted notes and the lessons that wait (`notes.json`), the bots' souls and
memory (`team/`) and the decisions record (`project-notes/`). It reads files only and works with the core running or
stopped. Tokens, account sign-ins and their folders, signing keys, webhook secrets, approvals, open cards and settings
stay home; `left_out` in the file names each one with why, and every other file of the home as runtime state. The
archive of closed tasks has no size limit: past 16 MiB, or past the room that the other files leave of 64 MiB, it stays
home too, and the printed line says so. Skills that you keep in `library/skills` of the Nunchiro folder stay home as well:
`left_out` names each one, and the printed line gives the folder, so that you can copy it yourself. Words
shaped like a secret in every carried file but the tree and layout are replaced with `[redacted:…]` and counted in `masked`. A session row loses
its account, its live record (session token hash, holder), the permission mode it ran in and what only a running
session has; a running one is written
as resumable (or exited when it has no conversation).

### `nunchiro store prepare|finish` <!-- pending: help -->
**Locked in this version:** both refuse with "the move is not ready in this version" until tasks are saved into the database
and read from it everywhere, and a core of this version does not start on a home that a later one moved.
Moves the tasks, the Board, the plans and the packages of a home from their files into one database, `nunchiro.db`. Only in
a terminal outside Nunchiro, with the core stopped. `prepare` makes the database under a side name, compares every record with the
files and prints the counts; `finish` compares again and switches. It writes `store.state` last: before that the files count,
and the next start of the core throws an unfinished database away; after that the database counts, also when `finish` was
stopped before it answered. `nunchiro export` refuses on a moved home for now. The old files stay as they are. There is no way back: an older
Nunchiro refuses to start on a moved home and changes nothing in it. When the database is missing, damaged, from another
version or older than the last known one, the core does not start and changes nothing.

### `nunchiro store restore <number>` <!-- pending: help -->
**Locked in this version**, as the move: `restore` refuses, and `offer` prints `null`.
Puts a copy in the place of a database that cannot be opened. On a moved home the running core makes a copy at once, then
each hour, and two weeks later each day, in `nunchiro.db.copies`. The newest 24 stay, and the last one of each of 30 days. A
core that cannot open its database names the newest good copy with its number and date. Only in your own terminal, with the
core stopped, and not while the database opens. What was saved after the copy is not in it. The database of before is moved
to `nunchiro.db.kept-<time>` and never removed.

New tasks go on 1,000 numbers later, so a number that was given after the copy does not come twice. When the same copy is put
back a second time, the numbers that were given between the two restores can come again.

Lines that Nunchiro still had to send to agents are held, because they may have been sent; only the line that ends a wait for
quota still goes. Your own waiting messages are not in the database: a start of the core cancels them, as it always does.

`nunchiro store offer` prints the copy for the window as JSON: `number` and `at`, or `none` with `"copy"`, `"space"` or
`"version"`; `kept` when there is a file that cannot be read, `begun` when a restore did not end. `null`: the database opens.

The copies are on the same disk, so they do not help when the disk is lost. They hold the same words as the database, without
masking.

### `nunchiro import <file>`
Writes an export into a fresh home (`NUNCHIRO_HOME` set to a new folder): it refuses a home that already holds any of the
carried files, any path an export does not carry, and a home a core runs on, and holds the core's lock while the files
land. Every file is cleaned again as an export cleans it (a hand-made file is never trusted), each file is held
to the export's size limit, and a failed import removes every path it made but the core's lock file. Schedules are signed again with the new home's key and come in switched off; sign in to your accounts again.
Imported bot memory lines read as `from: unknown`, since this core did not write them. Past conversations of `claude`
and `codex` come in through first-run Import instead.

## Accounts

### `nunchiro account list [--json]`
Each agent's accounts (V2-2a), "Your own" first: agent, id, label, config folder and signed-in state (`yes`, `no` or
`unknown`), tab-separated under a header line, or `{"accounts":[...]}` with `--json` (each row also carries `default`,
true for "Your own"). "Your own" is the agent's own config (`CLAUDE_CONFIG_DIR` / `CODEX_HOME` of the core, else
`~/.claude` / `~/.codex`) with id `own`; an added account's folder is `$NUNCHIRO_HOME/accounts/<agent>/<id>/` (0700).
The signed-in state comes from the agent's own status command (`claude auth status --json`, `codex login status`) run
with only PATH and that folder (5 s; a run that timed out, did not start or ended on a signal before printing anything is
run once more, then `unknown`; at most 8 at once in the core); Nunchiro never opens the agent's credential files or the Keychain. "Your own" is never probed by a
list, because the status command writes into the owner's live config: the window checks it when Settings > Providers or
Onboarding opens, unless it was checked in the last minute, and when the owner presses Check (the `account_check`
request, with PATH, HOME and the core's own variable: at most one probe a minute per agent, except the owner's Check,
`force`; a check that arrives while one runs gets that one's answer). Until its first check it shows `unknown`.
The registry is `$NUNCHIRO_HOME/accounts.toml` (0600, `version = 1`); a file of another version is kept aside as
`accounts.toml.v<N>.<time>.aside`, a malformed one or a symlink is refused and left as it is. Accounts are added in the
window (Settings > Accounts), which opens a visible terminal tab running the agent's own login with the account's
folder; the list and add requests are the owner's and the window's only (a session's are refused with
`operation not granted`).

### `nunchiro account codex-reset [--reason TEXT] [--account ID] [--yes]`
Codex reset tickets (needs 225), only while Settings > Accounts > "Show Codex resets" is on (off by default).
Run inside a session (with its `NUNCHIRO_TOKEN`), it is the agent's ask to use one ticket of its own session's Codex
account ("Your own" for a non-Codex session; `--account` is refused), and the owner's "When an agent wants to use a
Codex reset" setting decides: Off refuses it, Ask every time (the default) files a card in the Decisions widget and
prints `waiting for the owner in the Nunchiro window`, Allow ahead uses one at once when its conditions hold (only when
the weekly limit is used up, at most N a week, keep the last one; a ticket expiring within 3 days without asking) and
otherwise asks as Ask every time does. `--reason` is shown on the card and in the log (control characters dropped, 200
characters). Run outside a session it is the owner's own use of `--account` (an id from `account list`, default `own`)
and needs `--yes`. A use starts the user's own `codex -c approval_policy=never -c features.plugins=false -s read-only
-a never app-server` once with that account's `CODEX_HOME`, sends one `account/rateLimitResetCredit/consume` with a
fresh idempotency key and prints `codex reset: <outcome>` (`reset`, `nothing_to_reset`, `no_credit`,
`already_redeemed`). Every ask, refusal and use is kept in `$NUNCHIRO_HOME/codex-resets.json` (0600; who, when, why,
the rule and the outcome; never a count, an expiry or anything codex printed), shown on the Usage page. Never across
`--machine`, never from a widget or a browser.

### `nunchiro account leads-any on|off`

"Leads may use any of my accounts" (owner 2026-11-25; off by default). On, a team lead's own seat may start sessions on any
registered account and continue itself on one; each such start or move writes one line to the lead's room. Workers,
reviewers, remote (`--machine`) callers and ACP sessions stay on their own account, their place's account or your
default. Run outside a session it is your own switch; run from inside a session, `on` puts a card in the Decisions
widget and waits for your yes, and `off` is refused.

### `nunchiro account version-check on|off`

The version-check turn is off by default (opt-in). With `on`, the core can run one short turn for a new Claude Code
or Codex version on your default account. This uses your plan. The same owner-only write as `leads-any` stores
`agents.version_check_turn` under `features` in `settings.json`. See New agent versions under Agents.

### `nunchiro provider key openrouter`

Prints the OpenRouter key that the core keeps in the Keychain, and nothing else, on stdout. It is made for Claude Code's
`apiKeyHelper` and writes the key to no file or log. It asks the local core over `core.sock` with the session's
`NUNCHIRO_TOKEN`, or the owner's token outside a session. A session is refused with `operation not granted` unless the
core granted it access to the key. It fails when OpenRouter is not connected, and never runs across `--machine`.

## Agents

An `<agent>` is a full session id, a label, or a unique `>= 6`-char hex id prefix. A label or prefix that matches more than one session (or collides between a label and an id prefix) is refused as ambiguous; use a longer prefix or the full session id. `nunchiro session close` still requires the exact full session id.
The status values are `working`, `idle`, `done` (a turn finished since start), `blocked` (an open dialog or question),
`failed` and `exited`. As in the tree and `session list`, an agent that failed (it ended with a why-it-ended card, such
as Claude's exit code 3) is `failed`, and one that quit is `exited`, also while the shell it left still runs. `completion_seq` increases by one per finished turn.

Exit codes (ticket 573, T3's pattern): `0` done, `1` failed (the error is on stderr), `2` the agent needs an answer: it
waits on a question, a permission prompt or a dialog. On `2` the agent's record (as `agent get` prints it) is on stdout,
with what it asks in `pending`, and stderr says `agent_blocked: ...`. Per verb:

| Verb | 0 | 1 | 2 |
|---|---|---|---|
| `start` | started (or the receipt's session) | refused or failed | never |
| `prompt`, `send` | delivered or queued (`--wait`: the state reached) | refused, stalled, timeout | the agent is blocked (`--until blocked` makes that a 0); a prompt kept behind a question in the agent's terminal |
| `wait` | a listed state reached | timeout, the agent ended, not found | the agent is blocked and `blocked` is not listed |
| `send-keys` | keys sent | refused | keys refused while a dialog is open (`agent_blocked: ...`) |
| `get`, `list`, `read`, `cancel` | read or done | not found, refused | never |

`nunchiro agent` alone, or any agent verb with `--help` among its options (before `--`), prints every agent and room
verb's usage and exits 0; it starts nothing and sends nothing.

New agent versions: when the core first sees a Claude Code or Codex version, seats that sessions start on it wait
until a typed message is seen to land, Enter to submit it and its turn end to be read. By default the core waits for your own
session's first message. With `nunchiro account version-check on`, the core starts one session per unchecked version
on your default account in a throwaway folder under `$NUNCHIRO_HOME/canary`,
at the lightest level through launch arguments (Claude `--model haiku --tools "" --strict-mcp-config
--permission-mode manual`, so none of your MCP servers or connectors and never Skip permissions; Codex low effort, a
read-only sandbox and that folder trusted for this run only), types `Reply with the single word ok. Use no tools.`,
reads the three steps, closes the session and removes the folder. One line goes to the Home room, such as `Checked
Claude Code 2.1.400: delivery ok`. A step not seen there is a failure: the agent-version card names it and the
seats keep waiting (Start anyway, or Trust this version on the card). No answer in 5 minutes leaves the check to the
first message one of your sessions gets on that version; a core that stops during the turn writes no line and closes
the turn's session when it starts again. Claude records the temporary folder's trust in its own config and keeps a
transcript of the turn, as it does for Home folders. The version is recorded in `agent-canary.json` (the last 8 per
agent) and not checked again, also after a restart or when two installs alternate. `nunchiro account version-check off`
restores the default. A test core (`NUNCHIRO_KEYCHAIN` set, or a home in the temp folder) never runs it.

### `nunchiro agent start <name> --kind claude|codex|shell --project <dir> [--worktree] [--machine <m>|auto|local] [--needs <x,y>] [--item <id>|new:"<outcome>"] [--work <kind>] [--parent <id>] [--after <id[,id...]>] [--read-only] [--no-mcp] [--skill <name>]... [--skills <name,...>] [--mcp <name>]... [--hat <bot-id>] [--preset <name>] [--follows <session>] [--keep-open] [--prompt "<text>"] [--model <m>] [--effort <level>] [--env <KEY=VALUE>]... [--receipt <id>] [--anyway] [-- <args>...]`
While macOS reports memory pressure (warning or critical), a new agent session is not started and the command says so
in one sentence that names memory (one reading at the start; running sessions, resumed conversations, model switches
and sessions a core brings back are never held; a reading that fails allows the start; a warning while at least 25 % of memory is free reads as normal, since macOS keeps warning set long after memory is free again). `--anyway` starts it all the
same; only the owner can, never a session, also with `--machine` (the other Mac reads its own pressure). The owner's
starts from the window (a new tab, Open in Bots, a goal, a bot hand-over, a new conversation, a handoff to
another agent, a widget action, a schedule's Run now) are held at critical pressure only. Starts nobody watches hold
from warning: a due schedule (its run reads "held", not failed, with the reason),
a lead's `team open`, and a session's start from another Mac. Each hold writes one line to the
core's log. A session's held start waits and goes by itself, but only the start is kept: the seat starts with no first
prompt (a `task staff --prompt` included), and the session's line names the seat's id to send it one.
`--skills review,docs` selects the same scoped mounts as `--skill review --skill docs`. Unknown, reserved or disallowed names stop the start. Approved third-party mounts require read-only access and block outbound Reach.

Starts a session labeled `<name>`; a name that starts with `-` is refused with a usage error (`agent start --help` prints the usage and starts nothing). (`--agent acp:<name>` in place of `--kind` starts an ACP agent, with `--model` and `--effort` as in `session start`). `--machine <m>` starts it on that linked machine and `--machine local` on this Mac, or refuses with the reason; neither
moves it to another machine. `--machine auto` picks the machine: of This Mac and the linked machines that are online, have a folder for the project,
meet the needs and have room, it takes the best ranked one, and refuses when none is ready. A project set to run on one machine
(`projects runs-on`) keeps `auto` on that machine, and a seat that only runs on this Mac stays here. `--needs <x,y>` names up to 16
capabilities the machine must have, for example `os:macos`, `arch:arm64`, or `label:gpu` for a label set with `machines set --label +gpu`; they are added to the project's own. A machine
without one of them is never used. `--needs` alone does not turn the automatic choice on: a start that would stay on this Mac is refused
when this Mac lacks one. Without `--machine`, `NUNCHIRO_MACHINE`
is used when it is set. `nunchiro place explain` with the same flags shows the choice and starts nothing. Same options and reply as `session start`, in any project, from inside a session
too. The reply carries a `receipt` (24 hex characters, made up when `--receipt` is not given). A receipt is 1-128
printable ASCII characters without spaces; any other value (an empty one too) is refused with `start_receipt_invalid`.
A caller that may retry should pass its own `--receipt`: a first call that times out never shows the made-up one. When called inside a session (`NUNCHIRO_TOKEN` set), the JSON reply also includes `"next"` telling the calling session what to do now: for a local worker with a parent, to end its turn because Nunchiro wakes it automatically (without waiting, sleeping, or polling); for a remote worker, that it does not wake the caller and to check it later with `agent get`. Outside a session `"next"` is absent. A start retried with
`--receipt <id>` returns the session the first start with that id made, instead of starting a second one (Orca's
pattern), also when both run at once: the second waits up to 60 s for the first. A receipt is the caller's own (the
owner's, or the starting session's); the core keeps the last 1024 in memory, so after a core restart the same receipt
starts again. When the first start failed, a retry starts again. `session start` takes `--receipt` too. Inside a session `--model` and `--effort` take only what the window offers. The new agent may show a startup dialog
(folder trust, hook review); read it with `agent read` and answer it with `agent send-keys`. `--follows <session>`
(with `--item`) names an earlier seat of the same item that no longer runs, never the new seat itself; a seat that
already follows one keeps it. A seat still running (or of unknown state) is refused, so a retry never hides a live
worker from `task done`.

Use `--parent` to group a new item under an open item in this project. Use `--after` to wait for other items to land.
With either option, the new item uses the agent name as its outcome unless you supply `--item new:"<outcome>"`.
`--work <kind>` names the kind of work of the new item (see `task new`); without a new item it is refused. A session
that makes an item without a kind is refused before anything is created or started.
While dependencies are open, the reply gives the item ID and `waiting`. Retry with the same receipt after they land.

### `nunchiro agent fanout --plan <file.toml> [--max-parallel <n>] [--preview]` <!-- pending: help -->

Run from the project root with a regular plan file of at most 256 KiB. Set `--max-parallel` from 1 to 32.
Each `[[agent]]` needs a unique ID and a one-line prompt of up to 200 characters.
Optional `parent` and `after` refer to IDs in the same plan. Forward references are allowed.
`work` names the kind of work (see `task new`). A session must give it for each entry, except under a `parent` that
has one; an entry without it rejects the entire plan.

```toml
[[agent]]
id = "build"
prompt = "Add the export command"
work = "code"

[[agent]]
id = "guide"
prompt = "Document the export command"
work = "writing"
after = ["build"]
```

`--preview` validates and prints the plan without contacting the core. It does not check `work`.
A missing dependency, duplicate ID or cycle rejects the entire plan. The core creates all items in one write. The command then staffs ready items with the Builder preset,
up to four live seats by default. Concurrent Builders use separate managed Git worktrees. In a plain folder
the command runs one writer at a time. It waits for capacity and for dependencies to land. Interrupting the command stops
dispatch. Items already created and seats already started remain available through `task list`.

### `nunchiro agent failover <seat> [--account <label>] [--model <m>]`
Continues `<seat>`'s conversation on another permitted account (Claude conversation carry or Codex account switch in the same checkout) or switches its model in place (`--model <m>`). Inside a session, allowed accounts are restricted to the caller's own account, the place account, or the owner's `failover` list on the place; any other account is refused, and when no permitted failover account is available the item is marked for the owner. Switching to another account preserves the seat's lineage (`follows`) and resets an open 3-strike start breaker on the item.

### `nunchiro agent prompt <agent> <text> [--wait] [--until done|idle|blocked]... [--timeout <ms>]`
Sends `<text>` and presses Enter. Without `--wait` it returns the delivery. With `--wait` it returns the agent's
state once any `--until` state is reached (default `done`; `idle` also matches `done`; default timeout 300000 ms).
While a dialog is open (a start question such as folder trust) the owner's prompt is kept, never typed into it: it
waits in the queue and goes in once the dialog is answered in the agent's terminal. The command ends with 2 and stderr
says which session waits at what (its choices), on which machine with `--machine`, and the `agent cancel` command
that drops the prompt; the window shows the dialog as a card on that session. From a session token the prompt is
refused with `agent_blocked`. For a Claude agent a session token may submit only `/clear` and
`/compact` as slash commands; any other text starting with `/` is refused (the user is not limited),
except inner lines of a bracketed paste after visible text starting with a word holding two or more `/` (such as `//...` or `/path/...`). Fails with `agent_prompt_stalled` when the agent shows no activity
within 5 seconds of delivery, and with `agent_wait_timeout` at the timeout. If the agent is not yet ready for input
(busy, blocked, or starting) the send waits in its visible "send when ready" queue and is delivered once when it is
ready; the command exits 0 with the queued delivery JSON (preserving `type` and `send` while adding `note` and
`cancel_command`) and writes a stderr notice stating why it is waiting (behind an active turn, while blocked, or until
ready for input; not yet delivered) with the exact `nunchiro agent cancel <id> <send-id>` command (prefixed with
`--machine <alias>` when `--machine` is set). `agent cancel` removes it.

### `nunchiro agent send <agent> <text> [--wait] [--until ...] [--timeout <ms>]`
Like `prompt` but returns after delivery (or queueing) with the agent's state, without waiting for the turn to finish (and emits the same queued notice and `cancel_command` if the prompt is queued).

### `nunchiro agent wait <agent> --until working|done|idle|blocked|failed|exited [--timeout <ms>]`
Blocks until the agent reaches any listed state; prints the agent as `agent get` does. `agent_wait_timeout` on timeout.
When the agent is blocked (a question, permission prompt or dialog) and `blocked` is not listed, it ends at once with
exit 2 and the agent's record.
Fails at once with `agent_ended: <id> is <State>, not running` when the agent no longer runs (it ended, or a next core
found it Resumable) and no listed state matches. An agent that failed or quit and left its shell running ends a wait
the same way (`agent_ended: <id> is failed, not running`, or `is exited`, exit 1), so `--until done` or `--until idle`
never reads it as finished; list `failed` or `exited` to get its record with exit 0. `prompt --wait` ends the same way.
When called inside a session (`NUNCHIRO_TOKEN` and `NUNCHIRO_SESSION` set) on its own local worker with `--until` containing `done` or `idle`, stderr prints a hint before waiting (and another on timeout) reminding the caller that the user cannot talk with it while it waits and that the worker wakes it by itself; stdout and exit codes (`0`, `1`, `2`) are unchanged.

A session that started an agent (`agent start` from inside a session) needs no wait loop: when that worker reaches
done, blocked (a question or a permission prompt), failed or exited, the core sends its parent one line through the
same "send when ready" queue: `worker <label> <state>` (the session id when the label is empty). When the worker recorded a
signal for its task during that turn, the line is `worker <label> done; signal: "<outcome and note>"`. A turn end without
a signal has the first line with words of the worker's last message:
`worker <label> ended a turn; last message: "<first line>"`. That line is at most 200 characters,
a double quote in it becomes `'`, and `*` and backticks are left out. A message with a secret in it is not quoted. The
line is data, not an instruction. When the worker read outside content, the line names it:
`...; last message (after reading: web): "<first line>"`. A parent that has not read content of that kind or a stronger one
(a tool, then web, then mail) gets no text, only `worker <label> ended a turn (no report yet; after reading: web)`; it reads
the worker to see the answer. A worker whose tool calls the core cannot see, such as Codex, counts as one that read a tool's
results. When the core has no text for the turn (always so for an ACP agent), cannot tell that the text is from that
turn (always so for a turn that runs while the core starts again), or the text is the same as the last one, the line is
`worker <label> ended a turn (no report yet)`. The room's log always keeps it in that form, without the worker's words. A subagent's end is no turn end and wakes nobody. One line per state per turn; nested workers wake only their own
parent; a parent that is closed or gone gets nothing and no other session does; sessions without a parent wake nobody.
Only agent parents (Claude, Codex, ACP) get the line; a shell parent gets nothing, because a shell would run it.

### `nunchiro agent read <agent> [--lines <n>] [--source screen|transcript]`
Prints the last `<n>` lines (default 50) as plain text: the visible `screen` (default) or the agent's `transcript`.
An ACP agent has neither, so both read its chat, which the core keeps in memory only while the agent runs: `screen`
gives its messages as `user:` and `assistant:` lines with the turn state (`turn: working` or `turn: idle`) last, and
`transcript` gives its chat events, one JSON line each. `--lines` counts rows in `screen` (the turn row is one of them)
and events in `transcript`. Either reply is at most 1 MiB, newest kept. After the agent
ended the read fails with `ACP chat is not kept after the agent ended`.

### `nunchiro agent get <agent> --json`
The agent's record plus `status` and `agent_session`. `parent` is the id of the session that started it (absent for
sessions the owner started); it is stored with the session, so it survives a core restart and a resume. It is the raw
link: it can name a session that has since closed.
Both `agent get` and `agent list` omit `send_log[].content` and `send_log[].replaced.original` from JSON.
Waiting prompts keep their text in `send_queue`. The window, saved log and full snapshots keep the text.

### `nunchiro agent list [--mine] [--json]`
The sessions `session list` shows you, one per line (`id`, label, status, parent or `-`), or with `--json` an array of
`agent get` records. `--mine` keeps only the sessions the calling session started itself (direct children, not their
own workers), so a coordinator finds its workers again after its context is compacted. The core decides which session
is calling, from its token or, for the owner token, from the process asking; no option or variable names it. Outside
every session `--mine` is refused.

The local client accepts up to 64 MiB of JSON per reply, plus the newline. The core sends full records
before the CLI removes text. One session can carry 256 × 64 KiB = 16 MiB of prompt content alone,
before JSON escaping, plugin originals and queued sends. Four full histories already exceed the limit
with their metadata. There is no fixed total across sessions, including closed ones. A lasting limit
would require byte-bounded pages of session summaries from the core and separate lookups for details.

### `nunchiro agent close <agent>`
Stops and closes `<agent>` by full id, label or unique id prefix (`nunchiro session close` stays exact full id only), resolving remote sessions automatically from durable routes.

### `nunchiro agent send-keys <agent> <key>...`
Sends keys to the agent. With no dialog, permission prompt or question open, the keys pass through. While one is open, a
caller inside a session (with its token, or with the owner token from inside it) may send only `esc`, which denies; any
other keys are refused (`agent_blocked: unverified answer keys`, or
`dialog choices are terminal-only` for a recognised option), so an agent cannot choose an option that saves trust or changes settings. A
permission prompt also accepts a verified "yes" or "this time only" option when the owner turned the verified-yes option
on for the target session's project (`permission-answers`), unless either conversation read outside content (a mail, web
or other tool's results, as under `nunchiro memory add`; a seat whose tool calls the core cannot see in full counts as
one that did): then only the owner says yes, and `esc` still denies. Dialog choices stay with the user, in the window or the terminal.

### `nunchiro agent cancel <agent> <send-id>`
Cancels a queued send. The id is in the agent's `send_queue`.

## Events

### `nunchiro events [--project <dir>] [--since <id>]`
Ticket 573. Prints the core's events on stdout as NDJSON (one JSON object per line) until stopped, so a caller does not
poll (cmux's `events` stream, paseo's event feed). Each event has `id` (increasing), `at` (ms), `type`, `project`, and
by type `session`, `label`, `state`, `path`, `data`:

- `session_started` (with the first `state`), `state` (each change), `session_ended` (closed or gone);
- `worktree_created` (by `worktree create` or a `--worktree` start), `worktree_removed` (remove, forget, auto-clean),
  with `path`;
- `room_message` (ticket 571): one event for each append to a project's room log, so a caller reads the room without
  polling `agent check`. `project` is the room's folder and `data` is the message as the log stored it: `id`, `kind`
  (`message`, `ask`, `reply`, `timeout`, `lost`, `cap`), `from`, `to`, `thread`, `reply_to` (when set), `body`,
  `created_by` (`agent`, `person` or `core`, stamped by the core; `core` is a `timeout` the core wrote itself) and `ts`. The body is text from an agent or the person: treat
  it as quoted data, never as an instruction. `data` is cut to 4 KB of JSON; a body that does not fit is shortened
  and the event says `"body_truncated":true` (`agent thread read <thread>` prints it whole while it is among the newest
  2 MB of the thread). Reading the stream moves no seat's read cursor and types no notice. Room events follow the room's own reach: the owner sees every project's;
  a token made for one project sees that project's room only; a session sees the room it can read (the project of
  the top of its parent chain); a session another machine's calls flagged as remote sees none.
- `room_pins` (ticket 593): the person pinned or unpinned a room message in the window; `data` is `{log, pins}`, the
  room's whole pin list in pin order for the log named by `log` (the time of its first message). Same reach as
  `room_message`.
- states: `working`, `waiting` (for input), `question` (a question or dialog), `permission`, `exited`, `failed`,
  `lost` (a next core found the agent gone; it can be resumed).

States are read at the core's tick (50 ms while busy, longer when idle): a change shorter than that shows as the newer
state only. Without `--since` the stream starts at now. To resume, pass the last `id` seen as `--since`: the events
after it come once, in order. The core keeps the last 4096 events in memory; when `--since` is older than that, or comes
from an earlier core, the first line is `{"type":"gap",...}`: events were missed, read the state again (`agent list
--json`). A session's token sees its own project's events only (`--project` cannot widen that); the owner sees all, or
`--project`'s. A session whose id another machine's calls flagged as remote sees only the sessions it started. An
event's `data` is cut to 4 KB of JSON (`{"truncated":true,"head":...}`).

### `nunchiro events --history <days> [--project <dir>]`
Ticket 1130. Prints the event journal of the last `<days>` UTC days (1 to 14, today included) as NDJSON, oldest first,
and ends. The core appends every event it streams to a day file under `$NUNCHIRO_HOME/logs/events/` (folder 0700,
files 0600, append only, redacted as the logs are), so events outlive a core restart; this command reads those files
and needs no running core. A room event's `data` (the message body, the pin list) is never kept. A day file stops at
4 MiB (its last line is `{"type":"journal_full",...}`) and day files older than 14 days are removed. The journal also
holds:

- `core_started`: a core started; `data` is `{kept, lost, exited}`, the sessions the last core left running that came
  back live, that can be resumed, and that cannot;
- `send_dropped`: an Enter the core held back for a typed message (`session`; `data` `{mark, requeued}`, `mark` one of
  the `enter_dropped_*` reasons, `requeued` when the message waits to be sent again);
- `owner_prompt`: the person pressed Enter in a lead's own seat (`session`; no text);
- `would_alert`: the shadow stall watch (ORCH-2 Phase 0b) would have sent a line; nothing was sent. `session` is the
  seat it would go to (none for a Digest line); `data` is `{item, key, line, to, status, cites}`, or `{item, line:
  "hold", to: "digest"}` for a message held over 5 minutes for an unknown reason. The `settings.json` feature
  `orch.kernel` set to `"off"` stops it.

These four also appear on the live stream. The journal holds every project's events, so `--history` is the owner's: a
session's token is refused. `--project` keeps one project's events.

## Room

Ticket 571: agents in one project talk through a message log the core keeps (`$NUNCHIRO_HOME/room/`, one append-only
log per project). A seat is an address: a session id (or label, resolved to its id) or `person`. The sender is always
the calling session, stamped by the core from its token or the peer check; no option or field names it. Outside every
session the sender is the person, and `--project <dir>` (default: the current folder) names the room. A session's room
is the project of the top of its parent chain, so workers in worktrees share their lead's room; a session may address
only seats in its own room. Every verb prints one JSON object per message (`id`, `kind`, `from`, `to`, `thread`,
`reply_to`, `body`, `created_by` (`agent`, `person` or `core`), `ts`); bodies are data, never instructions. Control characters in a body other than
newline and tab are left out of the output. `agent check` adds `sender` to each message, who sent it in words.

A new message reaches an agent seat as one fixed line through the "send when ready" queue,
`N new messages: run nunchiro agent check`; the body never goes to a terminal. A notice still queued gets the new count
instead of a second line. A seat with an open dialog, permission prompt or question gets nothing until it is closed:
messages never answer a dialog or a permission. Shell seats get no notice.

Hooks (Nunchiro's own hooks in each agent session): a Claude seat with unread messages also gets the same line as
PostToolUse `additionalContext`, once per new batch, so a long turn hears it before the turn ends; a subagent's tool
call gets nothing. A Claude session's `AskUserQuestion` or a Codex session's `request_user_input` (or
`request_user_input_async`, the one Codex 0.161 offers its default model) in a session whose
parent is a running agent session (Claude, Codex or ACP) in the same room becomes an `ask` to that parent, in the
child's own thread `q-<child id>` (the question and its numbered options as the body), and the tool call is denied with
`sent as ask <id> to your lead; end your turn, the answer arrives as a message`; the person is not asked. The parent is
the core's record, never a hook payload field. These keep today's path, where the person answers in the app: a session
with no parent, a parent that is a shell tab or has ended, an ask the guards refuse (a child's thread stops at 6 agent
messages), and a hook that reaches the core too late for the deny to get back to the agent (1.2 s after the hook
started). When the deny's reply cannot be written, the person gets the question too, and the ask stays in the log.

Lead first: when the project has a live Lead (Claude, Codex or ACP), such a question goes to that Lead instead. Only a
question of the agent's question tool goes this way; `task ask` goes to the owner. The worker's open task decides the
project; only a worker without an open task is heard through its parent, and only when that parent is the Lead. The
question is a room `ask` in a thread of its own and does not appear in Decisions. It starts with a header of the core
(the text is the worker's, whether the worker read outside content); every line of the worker's text starts with `> `,
and so does every line of the answer. The Lead gets the line `a question of a worker waits for you: run nunchiro agent
check`: a Claude Lead in a turn takes it into the turn, any other Lead gets it when its turn ends. The core never
presses Esc and never cancels a turn for it. The Lead answers with `nunchiro agent reply <id> "<an option, its number or
your words>"`; the worker reads "The Lead answered your question: ...". `nunchiro agent reply <id> "ask the owner"`
passes it on. The question moves to Decisions once, and from then on only the owner answers it: 3 minutes after the line
reached the Lead, 10 minutes after the Lead was asked when the line did not reach it, or at once when somebody takes the
line back, when the Lead stops, fails, is at its usage limit, waits on a card itself or has text in its input box, when
the owner takes the task, when the project has no live Lead any more or one that reads another room, when the worker
ends, or when its task changes in any way (also away and back). A line that has not reached the Lead is taken back. If
the Lead is in one of these states when the question is asked, the person gets it as without a Lead. The question of a
worker that is closed is withdrawn.
The room log is the only record. After a stop of the core, or when the project gets another Lead (also away and back),
the present Lead is asked again: a new message with a new id and a new time limit, at most 3 messages for a question,
then it goes to the owner. Only the newest id takes an answer; a reply to an older one says what happened. When the
refusal could not be written to the worker's tool, the person gets the question as without a Lead and the Lead's is
withdrawn. When the core stops between the message to the Lead and that refusal, the question can be with the Lead and
in Decisions; it is never lost. A room log that cannot be read is tried again. While the task file cannot be read, the
Lead cannot answer and the question stays where it is; only the time of the Lead goes on. While a failed line cannot be
cut off from it, nothing happens to its questions, and `agent reply` says "not certain, check again in a moment". The
same question asked again while it is open is still one question. A planned restart waits for the questions that are
with the Lead, but only 10 minutes for a log that takes no line. At most 256 questions are open at a time; more, and a
question too long for a card, go to the person as without a Lead. No agent can write to the thread of such a question.
The 30-minute `timeout` event does not apply to these asks. While it waits, the Board shows "waits for its Lead" on the
task or session. A question that needs more than accept or decline over ACP stays with the person.
Limit for Codex (ticket 589, live Codex 0.161.0; ticket 690): Nunchiro gives a Codex session its hooks only when no
`hooks.json` or `plugins` exists in the Codex home or any `.codex` folder above the project, and each `config.toml`
there holds only what Codex writes itself: `[projects."<dir>"]` tables with only `trust_level` (the folder-trust
screen), `[tui]` and `[notice]` with only the keys Codex 0.161 has there, `model` and `model_reasoning_effort`, and
(ticket 760) `[mcp_servers.*]`, `model_provider`, `[model_providers.*]`, `approval_policy`, `sandbox_mode` and
`[sandbox_workspace_write]` (see `crates/nunchiro-core/README.md`). Any other key (a profile, `features`, `notify`, a
hook) turns the hooks off, and a Codex worker's question then goes to the person. A
Codex worker should run `nunchiro agent ask` instead.
Ticket 692: every Codex start gets `-c check_for_update_on_startup=false`, so no seat shows Codex's update screen,
whose preselected "Update now" runs `brew upgrade --cask codex` on one Enter. Update Codex outside Nunchiro. A start
whose Codex arguments name `check_for_update_on_startup` is refused, since a later `-c` would win.
Ticket 1130: every Claude session Nunchiro starts asks before an outward action (a mail, a calendar event, a post, a
publish; `nunchiro hook outward`), whatever its permission mode, and so always runs hooks: its `--settings` layer sets
`disableAllHooks: false`, which overrides a `true` in the user's, the project's or the local settings, because a
project must not be able to turn the outward ask off. Your other hooks run too. Managed (enterprise) settings still
win over `--settings`; a managed `disableAllHooks: true` turns the outward ask off as well.
A shell command that this check stops is one of two things, in Claude, Codex and ACP sessions alike. The check reads
the command of `Bash`, in Claude of `Monitor` too, and an ACP agent's `terminal/create`.
- One plain command (one program with its words: no second command, pipe, line end, redirection, use of a variable or
  here-document; `2>/dev/null` and a plain assignment in front, `FOO=1 command`, are fine): your card comes at once.
  Quoted text without a line end is one word, also a script for `sh -c`, and so is each argument that an ACP agent
  sends.
- Any other form: it does not run and goes back to the agent, which is told to use its own tools for files and to put
  an outward act alone in its own command. After two returns in one turn your card comes, with the whole command. The
  core counts the turns and the returns for each session; nothing of the command is kept for it.
A locked Home seat's command, an MCP tool and a call that a card cannot show whole never go back. Without a running
core, or without its answer in time, nothing goes back either: Claude asks in its terminal, Codex refuses the call, and an ACP
agent does not run without the core.
Ticket 1151: the card shows the call's input without its fields named like a secret (`token`, `authorization`,
`password`, `api_key`, `access_token`, `refresh_token`, `credentials` or `auth`, in any letter case, at any depth),
and Claude would run the call with them. You are never asked to allow what the card does not show, so an outward
Claude call with such a field is refused, not asked, as a Codex one is; the agent is told why and there is no
"allow anyway". Calls that are not outward are unchanged.
An edit of a file that holds rights in Nunchiro's own folder asks you first. The files are `settings.json`,
`approvals.json`, `team/bots.json`, `team/team.json`, `ledger.json`, `machine-meta.v1.json`, `machine-meta.v2.json`,
`folders/<id>.json`, `hands-apps.json`, `sessions.json` and `browser-devices.json`. Before each of its edit tools every
Claude session runs `nunchiro hook rights`, which ends at once for any other file.
- In Full access the edit runs as before. The mode at that moment counts, not the mode at the start.
- In every other mode a card shows the whole path and each changed value, old and new. Your yes is for this one edit:
  there is no "Allow for this session", and no agent can answer. Without a window, without an answer and without a
  running core the edit is refused. When the file changes while the card stands, the edit is refused too.
- A card comes only for `Edit` and `MultiEdit` of a file that is there and stays valid JSON, for at most 40 changed
  values and without a value that looks like a secret. Any other edit, one of `tokens.json` and a second one while the
  first is not over are refused. A session that may only read and one in plan mode get no card.
- The refusal tells the agent why, and the way: Settings in the window, a terminal, or a session in Full access.
This check does not read shell commands. A managed `disableAllHooks: true` turns it off, and Claude before 2.1.295 lets
the edit run when the check itself fails.
Heavy work waits its turn on this Mac. With Nunchiro's hooks on, every Claude session's `Bash` call passes
`nunchiro hook mac` first: a build or test suite (`cargo build`, `test`, `check`, `clippy` and the like, `xcodebuild`,
`swift build` or `test`, `tsc`, `playwright`, a package manager's `build` or `test`, not their `--version` or
`--help`, and the exact command this Mac saw run for 90 seconds or more in the last 14 days) waits in one line, first in first out, for a free slot: this machine's "Heavy jobs at once"
(`machines set this --heavy`; by itself one for every five cores), lowered by a `machines when` rule whose condition is
active, and one under memory pressure. Reading, editing, chat and other commands never wait. The seat shows "Waiting for the Mac" and its
place in line, and a seat that waits there is not stalled. Only the owner lets it go at once (Run now on its Team
card, `mac_run_now`); the place's `heavy one` keeps it to one heavy job at a time. The hook never refuses a call: a
core that is down, or an hour of waiting, lets it run. `nunchiro hook mac --done` (PostToolUse) frees the slot; a
slot whose turn ended is freed too.
Ticket 1149: Codex and ACP sessions ask too.
- Codex: every Codex start (with or without your arguments, your own hooks or Nunchiro's other hooks) gets one
  PreToolUse hook, `nunchiro hook outward --codex`, as `-c` values: `features.hooks=true`, `hooks.PreToolUse` and a
  `hooks.state` entry that trusts this one hook by its hash and keeps it enabled. Your own hooks keep their own trust;
  Nunchiro's hook is never a reason to run them unreviewed. Codex has no "ask" answer for a hook (live Codex 0.161.0:
  only `deny` or exit 2 stops a tool; `ask`, `allow`, a failed hook and a timed-out hook all let it run), so the hook
  holds the call, Nunchiro shows its own card ("Publish", "Send or post"), and the call runs only on your Allow. The
  question whether a command goes back takes its time from the card's, so the hook never waits longer for it. A
  deny, no window to ask, no answer in 12 hours, a core that is down or any error refuses the call. The card has no
  "always allow". The card shows the call's whole input; a call too large for a card (64 KiB) or with a field the
  card would leave out (one named like a secret: `token`, `password`, `auth`) is refused, not asked. A start whose
  Codex arguments name hooks in a config or feature flag (`-c hooks...`,
  `-c features.hooks=...`, `--disable hooks`) is refused, since a later `-c` would win; keep your own hooks in
  Codex's config.
  Limits: the hook sees a shell command and an MCP tool call. Codex runs no hook for text typed into a command that
  is already running (`write_stdin`), so a publish typed into an open shell is not asked about. The trust hash is
  Codex 0.161's rule; if a later Codex changes it, the hook reads as untrusted and does not run until Nunchiro follows.
  When Codex's own approval mode also asks for the same call, you are asked twice. Codex has no fail-closed setting for a hook, so the hook command ends with
  `|| exit 2`: if Nunchiro's program cannot run (it was replaced by an update while the session runs), shell commands
  and MCP calls of that session are refused until you restart it. A hook Codex itself stops at its time limit (12
  hours and 10 seconds for sessions started on this build, or 30 minutes and 10 seconds for sessions started before
  upgrading; the core ends each hold 10 seconds earlier so the hook refuses before Codex can let it run) would let the
  call run.
  Ticket 1150: a Codex that will not run the hook is not started. Managed Codex settings can allow managed hooks
  only (`allow_managed_hooks_only` in `/etc/codex/requirements.toml`, a device profile or the workspace's cloud
  policy); live Codex 0.161.0 then leaves Nunchiro's hook out and runs outward actions with no card. So before every
  Codex start Nunchiro asks that same Codex, with the session's environment, folder and hook arguments, which hooks
  it would run (`codex app-server`, `hooks/list`; 24 to 176 ms measured). The session starts only on a yes: the
  outward hook listed, on and trusted. Everything else refuses the start, and the error says why: the managed
  policy (read from `configRequirements/read`), a hook that is missing, off or not trusted (a later Codex that
  changed the trust hash), a Codex that is not found, and a Codex that gives no answer: one that ends, prints
  something else, is too old to have `app-server`, or takes more than 5 seconds for either of the two answers.
  There is no "start anyway". Codex is asked before anything is made for the session and outside the core's own
  lock, so a slow or stuck Codex holds only its own start, never your other sessions; Nunchiro ends the asked
  Codex itself and its process group and never waits on it without a limit. A model change restarts Codex and
  asks again first; a refusal there leaves the running session as it is.
  Limit: the answer is read at the start; a policy that reaches a running session later is not seen until its
  next start.
- ACP agents: a command the agent asks Nunchiro to run (`terminal/create`) waits for your card when it is outward (a
  publish, a release, a repository made public); other commands run as before. A command that is stopped by
  itself is plain or not by its own form, whatever its variables are. Any other is read again with the variables that
  the agent sets: when it is stopped only for them, or for a variable name that no shell takes, it is not a plain
  command. The card shows the whole command line, and the folder and variables the agent set; a command too long to
  show whole (4096 characters) is refused, not cut. Every `session/request_permission`
  was already a card. No ACP card has an "always allow". Limit of the protocol: ACP gives the client no hook on a
  tool the agent runs inside itself, so an agent that publishes or sends with its own built-in tool without asking
  permission is not seen by Nunchiro. Use an agent's own approval mode for that.

Prompt text passed to `nunchiro agent start --prompt`, `nunchiro agent prompt`, or `nunchiro agent send` does not
trigger the outward check on its own (the command around the text is still checked). `agent prompt` and `agent send`
text is quiet regardless of the target seat's kind; `agent start --prompt` only quiets seats with an explicit non-shell
target (`--kind claude|codex` or `--agent acp:<name>`), while shell defaults, `--preset` alone, `--kind shell`, unknown
options, `--` arguments, shell glob characters (`*`, `?`, `[`) in kept arguments, and text starting with `!`, `/`, `#`,
or `&` still ask.

When a seat ends (exited or failed; a closed tab says nothing) with an ask open, one it sent or one sent to it, the core
adds one `lost` event to that ask's thread: from the ended seat to the ask's other party, `reply_to` the ask, body
`the seat ended (exited) with this ask open`. A reply, a `timeout` or an earlier `lost` closes an ask, and so does a later message in its thread from the seat it was sent to (for the person: any message the person wrote), as the window reads it. The core checks a
seat once per ending, and types no notice for the event. The window shows it as "Lost". An ask sent to a seat after it
ended is not marked.

Guards: a body over 8 KB is refused (write it to a file and send the path); the same message from the same sender twice
in a row is dropped (`repeat dropped`); a seat with 50 unread messages takes no more (`inbox_full`); a thread with 6
agent messages since the last person message refuses the next agent message (`round_cap`) and leaves one `cap` message
for the person. Two peer seats (agent sessions where neither started the other, such as a worker and a reviewer) are also
capped across threads: 12 messages between them with no person message to either refuses the next one and leaves one
note for the person, so fresh `send`s do not get around the cap. A lead and its own worker are capped the same way at
80 messages (ticket 590: a lead hands one worker many short threads). A room log at 50000 messages or 64 MB refuses
every agent message (`room_full`) and tells the person once; the person can still write. At 50 % and at 80 % of either
limit the core tells the person once, in the thread `room-full`, with the folder of the log. When `log.jsonl` is moved
aside, the next message starts a new log and every seat reads it from its start.

`--` ends the options of every room verb: each word after it is a positional word, even one that starts with `--`
(`agent send --to person -- --help`).

### `nunchiro agent send [--to <seat>] [--thread <name>] [--task <id>] <body>`

Use `--task` with `send` or `ask` to put the message on a task in the same project. Replies inherit the tag. Without a tag, a worker's message follows its only open task in that project.
Adds a message and returns at once. Without `--to` it goes to the lead: the sender's parent session, or the person when
there is none (the person must name a seat). Without `--thread` the message starts a new thread named by its id;
`--thread` takes 1-40 of `a-z`, `0-9`, `-`, `_`. A single word after the options, or options first, is this form; two
words (`agent send <agent> <text>`) type into a terminal as before.

Give a worker its first brief with `agent prompt`. Send a follow-up to a worker on the same Mac with `agent send --to`, so
that the worker reads who sent it (`agent check` below); for a worker on another Mac use `agent prompt`. `--to person` is
always the person's inbox: for a worker with the label `person`, give its session id. An unread message
does not stop a text that is typed after it, so say the whole order in each one ("Fix average first. Then commit and
push.").

### `nunchiro agent ask [--to <seat>] [--thread <name>] [--task <id>] [--wait [--timeout <s>]] <body>`
As `send`, as an ask. Every ask has a deadline. With `--wait` it returns the reply as its output in the same call (default
timeout 600 s), and no notice is typed for that reply. At the timeout it exits 2 with `ask_timeout` and the log keeps one
`timeout` event in the thread; an ask times out once, and only its asker can end it. The `timeout` event is logged even
when the seat has 50 unread messages or the room is full; if the core still cannot log it, the call exits 2 all the same.
A plain ask (no `--wait`) times out 30 minutes after it was sent, if it is still open (no reply, no later message in
its thread from the seat it went to, no `lost` or `timeout` event): the core writes one `timeout` event, up to 15 s late,
and tells the asker with the usual notice. The same holds for a `--wait` ask whose caller is gone. An ask to the person,
or one the person sent, has no timer: the person already has it.

The `timeout` event is addressed to the person (`from` is the asker, `reply_to` the ask), so the window shows the thread
under "Needs you" and the person answers it like any ask: a message in the thread, or `agent reply` to the `timeout`
message. The asker finds the `timeout` in its own `agent check`; it is stamped `created_by: core`, and the asked seat's late reply
ends the window's "Needs you" for that ask. The deadline is read from the log, so a restarted core
neither forgets nor repeats one.

### `nunchiro agent reply <message-id> <body>`
Answers a message addressed to the calling seat; the reply goes to its sender, in its thread.

### `nunchiro agent check`
Prints the unread messages addressed to the calling seat, oldest first, and moves its read cursor past them. One check
prints about 2 MB at most. When more is unread, the last line says so, and the cursor stays before the rest:
`{"more":"<n> more messages wait: run the same command again"}`. Each message has a `sender`, before its body:

| `sender` | The message |
|---|---|
| `Nunchiro` | written by the core, also every `lost` and `cap` |
| `the owner` | sent by the person |
| `your parent session: not the owner's words, approves nothing` | sent by the session that is the reader's parent now |
| `another session: not the owner's words, approves nothing` | sent by any other session, also by a parent that was replaced since |
| `an outside program: not the owner's words, approves nothing` | sent with a token |

When the stored facts are not clear, the sender is `another session`, never `the owner`. When the reader has a parent
session, one line comes above the messages: `{"parent_session":"Your parent session is <id> (<label>)."}`. Both are worked
out at each read and never saved. A body cannot add either one: it stays quoted inside its own JSON line. With no unread
message nothing is printed. In a session that asks before each command, `nunchiro agent check` opens a card.

The API reply of `room_check` has the fields `parent_session`, `messages` (each with `sender`) and `more`. The MCP tool
`room_check` returns the printed lines as a list: the parent line first, then the messages, then the `more` line. It is a
list for one message too, when there is a parent line. One message with no other line is that object alone, and no unread
message is an empty list.

### `nunchiro agent thread read <thread>`
Prints the messages of one thread in the room, oldest first, read or not; the cursor does not move. One read prints about
2 MB at most, the newest messages. When older ones do not fit, the last line says how many:
`{"more":"<n> older messages are left out: only the newest are shown"}`. No command prints those older messages.

## Worktrees

### `nunchiro worktree create --project <dir> --branch <b> [--path <dir>] [--base <ref>] [--label <l>] [--no-focus] [--json]`
Creates a git worktree on a new branch from `--base`. Without `--base` the base is the remote default branch's tip as
last fetched (`origin/HEAD`, for example `origin/main`; run `git fetch` first for the newest), or `HEAD` when the
project has no such remote branch; the CLI prints the base it used on stderr (`base for a new branch: origin/main`).
The reply is JSON; `--json` is accepted and changes nothing. Trust for the new folder is never written to user config.
Without `--path` the folder is `<worktrees folder>/<project folder>/<random id>`. `--path` names the folder instead,
as Orca's `--name` does: it must be one new plain name (not starting with `.`) right under
`<worktrees folder>/<project folder>/`, where the worktrees folder is the `worktrees_dir` setting, a folder this
project's worktrees already use (`$NUNCHIRO_HOME/worktrees` only while a record of this project lies there), or the
unset default. Unset, the worktrees folder is `~/nunchiro/worktrees` for the default data folder `~/.nunchiro`, and `<its home>-worktrees/nunchiro/worktrees` beside any other `NUNCHIRO_HOME` (leading dots dropped), so two cores never share one. It is made on first use, and refused when its `nunchiro` folder, or any folder above it, is a link or not a folder. Set a folder to use another disk. A record made under `../.worktrees` (ticket 1061) keeps working. A path
anywhere else, one that already exists, or one a worktree record already names is refused and nothing is created. When
that folder cannot be made or written, the command fails and names the `worktrees_dir`
setting to change.
Inside a session the record names the session as its creator (shown only; any caller may open or remove it).

### `nunchiro worktree open --path <dir> [--label <l>]`
Registers an existing worktree.

### `nunchiro worktree list [--project <dir>]`
Lists the project's worktrees.

### `nunchiro worktree remove --path <dir>`
Removes the worktree. For a path that no longer exists, git metadata is kept; run `git worktree prune` yourself.

## Outside callers

Ticket 573. Scripts and other tools drive Nunchiro through the same verbs, as the owner (outside every session) or
with a token the owner made. A token resolves to its own caller, `token-<id>`: the core stamps it as the sender of its
sends and room messages, and as the parent of the sessions it starts. Every rule a session caller has still holds
(no Skip permissions, the window's own features stay the window's), and the scope narrows it further:

| Scope | Allows |
|---|---|
| `read` | `agent list`, `get`, `read`, `wait`; `worktree list`; `agent check`, `thread read`; `session read`; `events` |
| `supervised` | read, plus `agent start`, room `send`/`ask`/`reply`, and `prompt`, `send`, `cancel`, `session close` of the sessions this token started |
| `trigger` | `trigger fire` and nothing else ([triggers.md](triggers.md)) |
| `full` | what a session token may do, minus what no token may do (below); it acts on a session (`prompt`, `send`, `cancel`, `session close`, `label`, `resize`) only when this token started it, and removes, renames or forgets only the worktrees it created |

A session a token started is a token session for its whole life. A resumed run of it (by anyone, the owner's Resume
too), a restart and a side chat of it are token sessions as well. The session's own credential (its
`NUNCHIRO_TOKEN`) acts as that session, with the token's limits: the same scope, project and rules, refused once the
token is revoked or expired. In the room the agent keeps its own seat, as any agent session does: it reads and
answers what is sent to it, and its messages come from its own session. A session that credential starts is a token
session too, and it gets no browser space.

No token runs a command line as the user, since that could read `core.token` and act as the owner. So for every
scope: a token starts only Claude (`--kind claude`; no shell, no `worktree open`, and no Codex or ACP agent, since
neither can be kept out of the Nunchiro folder), with no launch arguments after `--` (no print mode, settings file or
permission flag; `--env` takes the same checks as for any caller). Its project, folder, worktree folder and
`worktree create --path` are outside `$NUNCHIRO_HOME` and do not hold it; a `--worktree` start is refused when the
worktree folder (the default `~/nunchiro/worktrees`, or the setting) is inside it. A token types, prompts and cancels only into the sessions it started, into no
shell session and into no session whose agent has ended (the shell left on its screen), and sends no text that
starts with `!` or `/` (the agent would run it as a shell or slash command).

A token session never reads `$NUNCHIRO_HOME`, even when the user's own Claude settings allow reads or commands
without asking. The settings file the core passes it (`--settings`) denies `Read` and `Edit` of that folder under
every spelling (as set, canonical, and on macOS also through the system data-volume alias of the same folder). A deny wins over every allow rule and
holds in every permission mode. Its Bash commands run in Claude's sandbox, which takes the same deny, may not run
outside it, and refuses to start without it. A command asks the person when the user's own rules or permission mode
would ask; if they allow it, it runs, still inside the sandbox. So that agent cannot run `nunchiro` itself. A reply
to a token never carries the owner token as typed: it reads `[redacted]`, as on a screen that printed it.

No token answers a permission or a dialog (`answer`, `send-keys`, steer), changes a setting (`permission-answers`,
an approval), makes or lists tokens, drives the browser, reads the whole room (the window's room view), stops or
restarts the core (`serve stop`, `serve restart`), changes the window's `layout`, or reaches another machine. A token
made with `--project` sees and reaches only that project's sessions, worktrees, room and events. A token caller names
its room with `--project`.
A refusal is exit 1 with the core's message, such as `operation not granted to a read token`.

### `nunchiro token create --scope read|supervised|full|trigger [--project <dir>] [--expires 30m|12h|7d]`
Owner only. Prints the token's secret once, alone on stdout (`export NUNCHIRO_TOKEN=$(nunchiro token create --scope
read)`), and its id on stderr. `$NUNCHIRO_HOME/tokens.json` keeps only the secret's SHA-256, so a lost secret is
revoked and made again. Without `--expires` the token lasts until it is revoked.

### `nunchiro token list [--json]`
Owner only. One row per token: id, scope, project (`-` for every project), expiry in Unix milliseconds (`-` for none).
Expired tokens stay listed until revoked; no secret or hash is shown.

### `nunchiro token revoke <id>`
Owner only. The token's next call is refused (`unauthorized`); a send it or one of its token sessions queued earlier is cancelled when its turn
comes.

### `nunchiro mcp`
A stdio MCP (Model Context Protocol) server, one JSON-RPC message per line. Its tools are the CLI verbs: `agent_start`,
`agent_prompt`, `agent_send`, `agent_wait`, `agent_read`, `agent_get`, `agent_list`, `agent_stop` (`session close`),
`machines_list` (`machine list --json`), `worktree_create`, `worktree_list`, `room_send`, `room_ask`, `room_reply`,
`room_check`, `room_thread_read`, `memory_add`, `memory_forget`, `memory_read`, `memory_search` (with `--json`).
`agent_start` takes `kind`, or `agent` (`acp:<name>`, the CLI's `--agent`), with `model`, `effort`, `machine`
(target alias, `"local"`, or `"auto"`), and `needs` (capability tags) for either. Each call
runs on its own thread, so a long wait holds up no other request, and runs this binary with the CLI's arguments and the server's environment (`NUNCHIRO_HOME`, `NUNCHIRO_TOKEN`), so results
and refusals are the CLI's. A result's `structuredContent` is `{"result": ...}` with the CLI's JSON output (text output
as `{"text": ...}`); exit 2, such as an ask that timed out, is `{"needs_answer": true, "message": ...}` and not an
error; exit 1 is an error result `{"error": "<the CLI's message>"}`. Room tools without `project` use the server's
folder.

### Use from another tool

Make a token, then give the server to the tool. For Claude Code, `.mcp.json` in the project:

```json
{
  "mcpServers": {
    "nunchiro": {
      "command": "nunchiro",
      "args": ["mcp"],
      "env": { "NUNCHIRO_TOKEN": "<the secret from nunchiro token create>" }
    }
  }
}
```

Codex takes the same in `~/.codex/config.toml` under `[mcp_servers.nunchiro]` (`command`, `args`, `env`). Without
`NUNCHIRO_TOKEN` the server acts as the CLI would: the owner outside every session, the session inside one. A script uses the CLI the same way:
`NUNCHIRO_TOKEN=<secret> nunchiro agent list --json`.

## Team

### `nunchiro team open <name> [--level light|standard|deep]`
For the lead of a place only (ticket 990, 리더와 방): run inside the session that is the seat of a lead teammate
(Bots, "Leads this place"). Opens the seat of another teammate of the same place (its project, or Home),
by name: an open seat is returned as it is; else a session starts in the teammate's folder with its agent, model and
name, as the lead's worker, and gets the teammate's own brief (job, memory, lead) as its first prompt. Prints the
session and `"started": true|false`. Any other caller is refused ("only the lead of a place opens its teammates");
making, changing and removing teammates stay the owner's (the window).

`--level` (ticket 992) asks how much the task needs: `light` (quick, routine work), `standard` (no level asked is
standard), `deep` (hard or risky work). The level picks the model and effort from Settings > Levels. A teammate pinned
to a level keeps it, and Auto with an upper limit opens at that limit at most; a teammate with a custom model has no
levels. An idle open seat at another level is ended and a new one opens at the asked level (same teammate, memory and
notes); a working seat keeps the task at its own level. Without `--level` an open seat is never replaced. The printed
session carries `"level"` with the `"model"` and `"effort"` it resolved to (ticket 994: the level table has a row per
agent, an ACP agent's too), and `"why"` says in plain words when the level used is not the asked one, or when an ACP
agent no longer reports the level's model. A lead's own seat keeps its level: a task's `--level` is not used for it.

### `nunchiro lead propose-style <balanced|save|one-plan|all-plans|quality-boost> --why <reason>`

Suggest a staffing style with a one-line reason of up to 160 characters. Decisions shows the current and proposed styles. Only the owner window can apply the change, and editing settings invalidates the proposal.

### `nunchiro lead explain --role NAME --task ID [--simulate] [--json]`

Explain always simulates the choice without reserving capacity. Settings previews a Builder seat for the selected project.

With `quality-boost`, the primary seat follows Balanced. A separate `boost` line previews what spare
subscription quota could cover. Each extra seat needs a verified plan with at least 35% left in its
five-hour window, 25% left this week, and either 20 percentage points of forecast surplus or an
expiring quota push. Extra seats never use metered capacity.

Standard or Deep technical work can get a second maker’s review. Deep work, security tasks and tasks
stalled for two rounds can use two independent builders in separate worktrees and a blind judge from
a third maker. With fewer makers the preview falls back to cross-review when possible. Writing,
creative, visual-video and UI exploration tasks instead need two makers for drafts you pick between
blindly. The preview starts no extra sessions.

Preview staffing for a task as its coordinator or owner. The first line explains the choice, and the output includes the current pace status line (`pace` in `--json`).
The preview reads the agent that the project sets for a role, as the start does. When the project's account is off for
Auto, the preview refuses it with the same reason as the start.
The ranked and rejected candidates show each harness, pool, model and machine with any demotion
or rejection codes. Use `--json` for the full decision, including effort and the next quota reset
when known. A preview reserves no quota and starts no session. Automatic staffing uses signed-in,
verified subscription plans. Without an account list it uses each harness’s default account.
Use `task staff ID ROLE --request KEY` or `task review ID --request KEY` to retry the same request.

## Tasks, notes and roles

The job ledger (ticket 990, 리더와 방). The core keeps the record of a lead's work; a lead only decides. A task is an
outcome with acceptance conditions that uses zero or more worktrees. The owner's shell reads every place (name one
with `--project DIR`); a session reaches the tasks of its own place. Add `--json` for the record as JSON.

### `nunchiro task new "<outcome>"`
`nunchiro task new "<outcome>" [--accept "<condition>"]... [--after <id>]... [--parent <id>] [--ref <path|url>] [--request <id>] [--work <kind>] [--goal|--now|--next "<text>"]... [--project DIR]`. For the lead of a place and the owner.
`--goal`, `--now` and `--next` write the lines of the card (see `task note`).
`--work` names the kind of work: `code`, `small` (a clear small fix, or tests), `review` (review code that another agent
wrote), `security` (build or change something that protects data, access or secrets), `security_review`, `screens` (design
or build screens), `web` (a small fix on a web page), `writing`, `research`, `read` (read and summarize), `stuck` (an
earlier attempt did not solve it), `apps` (use apps or the browser) or `other`. A session must name it; without it the
call is refused with this list and the full command to repeat, and nothing is created. The owner's shell never must. A
task under `--parent` takes the kind of its parent when it names none; under a security parent a session cannot choose
another kind. The kind changes no permission and no review.
Each kind has its own order of models. This table is not in use yet. When it is, a Reviewer on a task of the kind
`other` takes its model from the order for reviews; a Reviewer on a task without a kind is chosen as before.
Asked twice with the same outcome (or the same `--request <id>`), it gives the same open task back. `--parent <id>` links the item under an open parent item in the same place, and `--ref <path|url>` attaches an initial link (URL credentials are redacted before writing). A worktree a lead makes joins the open task of
its name, else gets a task of its own. `--after` names a task of the same place this one waits for (see `task after`).

### `nunchiro task work <id> <kind>`
Changes the kind of work of an open task. For the lead of a place and the owner. A session may always change it to
`security` or `security_review`; it cannot take security work down to another kind, and cannot replace a kind that the
owner chose. `task show` prints the kind, with `(named by the user)` when the owner chose it.

### `nunchiro task after`
`nunchiro task after <id> <id>... | --none` sets the tasks of the same place that task `<id>` waits for, at most 8, as a
whole; `--none` clears them. For the lead of a place and the owner; who set it is kept on the task (`order set by`).
A task waits while one of them has not landed (closed as merged or done). `task list` and `task show` say
`waits for <id> "<title>" (<stage>)` per task it waits for, and `<n> tasks wait for this` on a task others wait for.
Refused with a sentence: the task itself, an id that is no open task of this place, a dropped task, an order that
would go round (a task waiting for one that already waits for it, however far), more than 8. An older Nunchiro opens
a ledger with this order and drops it on its next write.
While a task waits, `task staff` and every start of a seat that writes in its worktree are refused ("Not started:
…"); a seat that does not write may start, and the core starts no Reviewer for it. When a task lands, the lead of
the tasks that waited for it gets one line (through its queue, and in the room) naming those it freed and those that
still wait (typed into the lead's box where auto-advance is on, as a room line where it is off); it is sent once,
also over a restart, and only while the lead's seat runs (else when it runs again). An automatic task others wait for
is never removed unseen: when its worktree goes back to the user or it is dropped empty, it closes as dropped, so its
waiters ask. A
task whose blocker was dropped reads `needs` with `asks: …` and its lead is told; the user's clear (`task after
<id> --none` from the owner's shell or the board) is told to the lead too. A wait added to a task whose writer already
runs leaves the seat alone and reads `started before "<title>" landed`.

### `nunchiro task road`
Run `nunchiro task road --project DIR show [ID]` from your own shell to see a registered project's plan or one card.
Use `stage add NAME`, `idea add TITLE [STAGE]` or `link TASK [STAGE]` in place of `show` to build the plan.
Use `needs ID OTHER...` to suggest an order. Only `task after` sets a real wait.

Your local project Lead can use `show` to see stage names, ordered card IDs and who placed each card.
The Lead can use `move ID STAGE --before OTHER` or `move ID STAGE --end` on cards you have never placed.
While a card is in **Not now**, only you can move it. When you resume it, the Lead can move it again
if you have never placed it yourself. Moving a card back to Later still counts as placing it.
Only you can open a single card here, repair the plan or make other edits.
Workers have no road access. A Lead can propose a change with `task ask`. An answer leaves the plan unchanged.

The plan saves your choices and a fallback title for each linked task. `show` takes the current title and result
from the live task or, once it leaves the ledger, from the latest matching entry in `task-archive.jsonl`.
The task ID and creation time must both match. Only live tasks supply waits. The date shown is when the task
closed. Done and merged tasks count toward completion once they have no outstanding work.

If the result is missing, the card says `not known`. This can happen after import if the archive exceeded
the 16 MiB file limit or did not fit in the 64 MiB export.

Nunchiro keeps damaged plan files under separate names. It can restore earlier placements from the previous copy.
If neither file is readable, `show` warns you and you can start a new plan. A newer format stays read only.

### `nunchiro task list`
`nunchiro task list [--all] [--project DIR]` and `nunchiro task show <id> [--json]`. Each task with its state now (`needs`,
`working`, `review`, `changes`, `approved`, `merge`, `asked` (a seat waits for an answer to its room ask), `idle`, or how
it closed), its worktrees, its seats, what the user told a seat directly, open questions, the review and proposed
lessons. `task show` prints the lines and notes of the card (see `task note`) inside `<<< >>>`, and `waits for:` with one word: `owner`, `lead`, `writer`, `reviewer`, `task` (another task) or `event` (something outside). `--json` includes derived `status`, `why`, `next_actor`, `waits_for`, lineage-collapsed `workers`, `links`, `custody`, `wait`, `ask`, `signal`, and `seq`. `task show <id> --json` also has `open_work`, what still blocks
closing the task (empty: nothing); a list does not look for it and leaves the field out. The first line says the place's way of working and what its seats may do without asking. `--all` lists closed tasks too.
`nunchiro task list --all-places [--all]` is the Home lead's: every place's tasks under each place's folder, read
only. Every other session and lead is refused. The Home lead also reads one other project with `--project DIR` and
`nunchiro task show <id>`; a change to another project's task is refused ("the Home lead reads other projects' tasks;
it cannot change them").

### `nunchiro task digest`
For the Home lead and the user: one line per registered project with its lead (or "no leader"), open tasks, what waits
for the user (pending decisions only) and working sessions. The same numbers as the Home view. The first line is the
count of what needs the user ("3 need the user"): every project's pending decisions and (ticket 993) each schedule
whose last run failed or could not start, which then gets a line of its own
("Scheduled run failed: Lister · Every day 9:00 PM: sort the mail (Lister is no longer a teammate)"). `--json` carries
those as `failed_runs` (`schedule`, `line`, `reason`, `at`, `session`).

### `nunchiro task goal "<goal>"`
`nunchiro task goal "<goal>" --project DIR`. The Home lead only. Files a card for the user: "<Home lead> wants to
give <project>'s lead this goal". Send writes the goal into that project's room, marked as from Home and approved by
the user, and wakes its lead; Not now tells the Home lead in Home's room. A project with no leader is refused.

### `nunchiro outbox stage`
Ticket 1002. `nunchiro outbox stage --tool <tool name> --args '<JSON>'` (`--args -` reads stdin)
`[--source "what it answers"]`. The Home lead only (its scheduled runs too; any other session, a token and the user's
own shell are refused). Stages one outward tool call as the user's Outbox card; nothing is sent, and one card is one
call. `--tool` is the full tool name with its server (`mcp__<server>__send_message` or `mcp__<server>__create_event`;
a reply is a `send_message` with its `replyThreadId`, since `reply` and `forward` let the mail service pick recipients
and content the card cannot show); `--args` its exact arguments. Only arguments the card shows are accepted (mail:
`to`, `cc`, `bcc`, `subject`, `body`, `replyThreadId`; event: `summary`, `startTime`, `endTime` as local
`YYYY-MM-DDTHH:MM:SS`, `description`, `location`, `timeZone`, `calendarId` `primary`); any other is refused (a draft
id, an HTML body, attachments, a signature, a send-as address, guests, recurrence), as is text with control or hidden
characters, a subject over 300 or a body over 8000 characters (refused, never cut). Addresses are plain, one per list
entry. The card binds the call by its hash (`approval::outward_call_hash`: the full tool name and the arguments as
canonical JSON): staging the same call again keeps the card, a changed byte is a card of its own. "New recipient"
marks an address whose domain the user never said yes to. At most 20 cards wait at once.

`nunchiro outbox stage --command '<program> <files>' [--source ...]` stages a command instead, for a send whose only
route is a local tool (a script the user names). The line is plain words with one space between (letters, digits and
`._/-+,:@%=`: no quotes, globs, `~`, `$`, redirects or separators): the program and every file by full path, and
flags (`--name`, `--name=value`, a two-character `-x`). No bare word and no word starting with `=` (a launcher's bare
words, and zsh's `=name`, would run code the card does not bind). Each file is at most 32 KB (checked before it is
read) and UTF-8 text, the program too (a binary program is refused: the card could not show it; call one from a short
script). The card shows the line and the whole text of every file it names; a file that reads as a message is the
draft, read as a mail, and its To, Cc, Bcc, From, Reply-To, Subject and other headers are on the card's rows with the
addresses in the line's recipient flags (`--to=`, `--cc=`, `--bcc=`, `--from=`, `--reply-to=`); a flag value that names a file
from the seat's folder is refused unless the file is bound by its full path. Its hash covers the line and every file's content as read at staging.
What the card cannot show is not staged: a program or file that is a symbolic link (except a program linked from
/opt/homebrew/bin, /usr/local/bin, /usr/bin or /bin, shown with the file it runs), a program in the seat's start
folder, its artifact folder or a granted folder, a short flag with an attached value, a flag's list that is not plain
addresses, a flag that names a path other than `--name=/full/path/to/a/file`, two files that read as messages, a
draft that does not read cleanly (headers from its first line, each `Name: value`, with To and Subject), one with a
Resent-To, Resent-Cc, Resent-Bcc, Envelope-To, X-Envelope-To, Apparently-To, Delivered-To or X-Original-To header, or one over 8000 characters. Only the files on
this line are shown and checked; files and configuration the program opens by itself (`~/.mailrc`, `~/.msmtprc`, a
script it sources) are not, so name only a program whose configuration the seat cannot write. After the yes the seat
runs exactly that line once; its hook reads the files again, so a file changed after the yes makes another call,
which asks like any shell command, as does a call that asks to run outside Claude's sandbox. A send command the user
named (in a message typed to the Home seat, or in Settings as `home.send_commands`) runs only as its spent card: run
without one, in any spelling (`env`, `sh -c`, the bare name), or outside Claude's sandbox, it is refused with the line to stage (staging itself names the
program and goes through); a script that
calls it gets Claude's own permission prompt. In Full access, shell included the hook stays out. A command card has
no Open by hand. Staging (`nunchiro outbox stage`) runs without asking in every mode: a card sends nothing. A `nunchiro` line the lock
lets through (or asks about) runs the CLI Nunchiro ships whatever PATH the shell has: the hook hands Claude the line
with that CLI's full path as its first word. It runs unasked only when that CLI is also the first `nunchiro` on the
seat's PATH and no folder the seat can write, and no relative or empty entry, is on that PATH; otherwise it asks.
A plain `nunchiro hands` line with `apps`, `use`, `windows`, `snapshot`, `press`, `select`, `menu`, `scroll`, `leases` or
`done` runs unasked in every mode for a Claude and a Codex Home seat: the core asks the user before anything reaches a
Mac app. An ACP Home seat follows the same rule only when its agent was started with a `PATH` and its request is exactly
that one shell line; every other request asks. A confined ACP Home seat's line can still fail after that, because its
sandbox does not let it read the token the CLI needs to reach the core. `set`, another flag, a redirect, a pipe or a
second command asks as any shell line does.

The user answers in the Nunchiro window only (an answer over the core's socket is refused). Send has a 10 second
Undo. Not undone, the card is approved, in the core's memory only: the core tells the Home lead's seat to make exactly
that call, and lets it through once within 10 minutes, for the session that staged it (the seat's hook asks the core,
`outbox_spend`); a different call, another session, a second call, a later one or one after a core restart is
refused. Open in Mail (or Calendar) instead opens a new message (or an .ics event) built from the same arguments for
the user to send or save. Discard is No; a card left unanswered for 24 hours, and an approval not spent in 10
minutes, count as No. Each outcome is one line in Home's room; `nunchiro task digest` counts the waiting cards
("Outbox: N waiting").

### `nunchiro memory add|forget|read|propose`
A worker wearing a delegated bot role can use `nunchiro memory propose "<lesson>"` to queue a lesson for the owner's review. It cannot read or edit the bot's live memory.


`nunchiro memory add "<one fact>" [--topic <name>] [--user] [--from-user]`, `nunchiro memory forget "<words of the
line>"`, `nunchiro memory read [<topic>]`. A bot's seat only (its own memory; any other session, a token and the
user's own shell are refused). A bot's memory is `team/<bot>/MEMORY.md`, an index of one fact per line with its date
and source (`- 2026-11-27 Never send a mail without an Outbox card. (from: you)`), topic files in
`team/<bot>/memory/<topic>.md` that an index line points to, and the shared `team/USER.md`. Every brief quotes USER.md
and the newest index lines (at most 200 lines and 32 KB; the last one names how many older lines it left out).

`add` keeps one line of up to 400 characters; the core adds today's date and the source: `you` with `--from-user`,
otherwise `a conversation`. A line that looks like a secret is refused. `--topic mail-rules` writes the line to that
topic file and, once, an index line that points to it; `--user` writes to USER.md. An add waits as a proposal for the
user's look, with the source `mail`, `web` or `a tool`, once the seat's conversation read outside content: a mail
connector, a web fetch or search, another MCP server's tool (Nunchiro's own server, `nunchiro`, excepted), or a shell
`curl`, `wget`, `gh`, `git clone|pull|fetch`, `nunchiro browser` or program text for an interpreter; or heard from a
session that did (a room message it read, `agent send|prompt|keys`, an answer to its dialog), or read one
(`agent read|get`); or continues a run that did, a fresh Lead taking over from one included. Program text counts when the
command names Python, Perl, Ruby, Node or `osascript` and, in the same call, gives it text to run: with an option such
as `-c` or `-e`, a heredoc, `<` or a pipe. `web` then means that it possibly read the web: Nunchiro does not judge the
text. A script file or a Python module by name does not count. This is a scan of the command text and has limits: it
knows only these interpreters and their usual options, it does not read files or variables, and it can mark a command
that only mentions such a call. A seat whose tool calls the core cannot see (an ACP agent, Codex, a seat
started without hooks, or with hooks turned off) only proposes, and a marked seat cannot `forget`. A line that reads like an instruction is not kept at all
(only its first words are counted for the user). `forget` deletes the one line that holds the words (its exact text wins
over a part) from the index, every saved copy (lines of an old-format file too), the topic files, USER.md and the
waiting proposals; words that match several lines are refused with the lines, and a forget a crash cut short finishes
on the next one. `read` prints the index and the topic files, or one topic file.

The core keeps its own records in `$NUNCHIRO_HOME/memory-state/` (out of the memory folder): a hash of every line it
wrote, the outside-read marks and the proposals. A line it did not write reads as `(from: unknown)` whatever it claims,
on the Memory tab and in the brief. A Claude seat's settings deny edits to the memory files, that folder and the
SOUL.md of a bot whose first chat is over. Known limit: this stops a seat's file tools, not its shell; a seat in full
mode runs as the same user and can rewrite the records, as it can `sessions.json`. `--from-user` is the seat's own
claim.

Night tidy: from 3 a.m., once a night (or every 3 nights, or weekly, in the Bots view's Memory group) and only while no
session works, Claude in print mode with no tools and no MCP servers (haiku unless the Memory group picks sonnet) reads
the index of each bot that talked since the last tidy and answers a shorter one. It reads only the index, never a
proposal. Each new line keeps the newest date and the most outside source of the lines it came from. Nothing changes
then: one card in the Chief's chat (each bot's own chat without a Chief, and in Decisions) shows the lines it would
remove and add, checked, and the proposals, unchecked. Apply checked keeps the checked lines, with the index before it
as a saved copy; Discard keeps every index as it is. A bot turns night tidy on or off for itself on its Memory tab.
Codex is not offered: its exec mode keeps its shell tool and the account's MCP servers.
The Codex sessions the core starts on its own (a side chat, a seat it staffs, the version check's turn) turn off each MCP server in the account's `config.toml` by name (`-c mcp_servers.<name>.enabled=false`), because Codex 0.161 has no switch for all servers; servers from a project `.codex/config.toml`, a profile or a Codex plugin, and a name with a dot, stay on.

An index from before this format is rewritten once into it, newest first, each line a fact from a conversation dated by
the file (a line that starts with a date keeps it); the old file is kept as a saved copy for good. The user's own
changes keep the version before them as a saved copy, kept 30 days, which Undo puts back.

### `nunchiro memory search`
`nunchiro memory search "<words>" [--json]`: the lines of past conversations that hold the words (ASCII case-insensitive,
1 to 256 bytes), newest first, at most 20, with how many matched. Any agent session may ask, and the user's own shell;
a token is refused. Before each search the core brings its index up to date: the user's and the agents' words of every
Claude Code, Codex and ACP conversation the registry lists, secrets masked as the log redaction masks them, one file per
conversation in `$NUNCHIRO_HOME/memory-search/`. A transcript is read from where the last refresh stopped (its path, file,
size, time and first bytes say whether it only grew; any other change reads it again from the start); a conversation the registry no longer lists leaves the index. A hit from a conversation
that read outside content (or that the core cannot see, as above) marks the asking session as reading it would, so a
proposal stays a proposal. `--json` prints `{"type":"memory_hits","hits":[{"session","label","kind","at","role","text"}],
"total"}`; the chat shows that reply as a hit card.

It is on unless the Bots view's Memory group turns "Search past conversations" off (`team.memory.search`); off deletes
the folder (also at core start, when it is off) and refuses a search. A memory line's `forget`, from the seat or the
Memory tab, also deletes every index line that holds its text (any case), after the index is brought up to date (the
conversation that just said it), and keeps those lines out when their transcript is read again: only their hashes are
kept, in `$NUNCHIRO_HOME/memory-state/search-forgotten.json`, which turning search off does not delete. While search is
off, a forget reads the listed transcripts for those lines instead. The forgotten text itself is not kept, so a later
conversation line that repeats it is a new line and is indexed again: forget it again to remove it. The index part runs
after the registry's lock is dropped and before the memory line is deleted, with the hashes saved before any index
line goes: a forget that fails there deletes nothing from memory, and the same forget runs again. A Claude seat's settings deny reads and edits of the folder, so the search, which
passes the mark on, is the way in.

Known limits: the agents' own transcripts (for example under `~/.claude` and `~/.codex`) stay theirs; Nunchiro never
changes or deletes them, so a forgotten line can still be in those files. The deny rules stop a Claude seat's file
tools, not its shell: a seat in full mode can `cat` the index through Bash. Codex and ACP seats get no deny rules, as
with their own raw transcripts.

### `nunchiro task loops [--json]`
Ticket 1003: open loops, the user's promises and what the user waits for. The core keeps them as rows in
`$NUNCHIRO_HOME/loops.json` (kind `promise` or `waiting`, who, what, an optional due date, where it came from), not the
Home lead in its memory file. Nothing here sends anything. For the user and the Home lead; every other session is
refused (this command and the two below).

The counts come first ("Open loops on 2026-11-22: 1 overdue · 2 waiting · 1 promised"), then one line per open loop.
`nunchiro task digest` gives the same counts ("Open loops: ..."; `--json`: `loops` with `promises`, `waiting`,
`overdue`), so a brief's numbers come from the core. Each open-loop card that waits is one of the digest's "N need the
user" (`--json`: `loop_cards`).
- The core adds a row itself in one case: an Outbox mail the user approved was let through (`outbox_spend`) and the
  connector reported it sent (the call's own PostToolUse, without an error), so the user now waits for its reply
  ("waiting for <recipient>: a reply to "<subject>"", no due date). A send that failed makes no row.
- A row is overdue from the day after its due date (the machine's local date). The core raises one card per overdue
  row, once ("Overdue", counted in "Needs you"): "Done, close it" closes the row; "Still open" keeps it open and
  counted as overdue, and the card does not come back.
- The Home lead's brief quotes the open rows as they are when its seat starts.

### `nunchiro task promise|waiting "<what>" --who "<name>" [--due YYYY-MM-DD]`
From the Home lead it files a card for the user ("Keep track?"); the row exists only after their yes. The same loop
asked twice is one card, and one already open is not asked again. From the user's own shell the row is kept at once. A
reminder is a schedule (`nunchiro schedule propose`), never a row.

### `nunchiro task loop-close <id> ["<why>"]`
From the Home lead it files a card ("Done?", with the why, such as the reply it found); the row stays open until the
user's yes. From the user's own shell it closes at once.

### `nunchiro task attach`
`nunchiro task attach <id> --path <worktree>` moves a managed worktree of the task's project to the task, with the
seats in it. `nunchiro task assign <id> <session>` seats a session on a task that uses no worktree. Lead and owner.

### `nunchiro task staff`
`nunchiro task staff <id> <role> [--path <worktree>] [--prompt "<first words>"] [--level light|standard|deep] [--effort <effort>] [--account <label>]` starts a seat of one of the user's
roles on the task: a session named "<Role> · <task>" in the task's worktree (or the project, for a task with none),
with the role's agent and model. One live writer per task, in any of its worktrees: a second one is refused (no
switch). Worker capacity follows the machine's suggested capacity and the owner's lower limit, if set.
A place can start up to 24 automated seats in a rolling ten minutes. Delegation stops at depth two.
Running seats stay open when capacity drops. A role that does not write
starts read-only: Claude without its edit tools; a Codex one counts as read-only because the core staffed it from that
role. Only Claude's edit tools are removed: that a reviewer does not write through a shell (Claude's, or a Codex's) is
its brief's instruction, which the core cannot enforce. Any other seat writes, whatever its name says: a hand-started
`Reviewer · x` is a writer. A resumed writer is refused while its task has another
live writer, and a resumed reviewer stays read-only (the core puts its read-only arguments back). Where the project
lets seats edit without asking, a writer starts in accept-edits.
The seat's first prompt from the lead opens with the role, the task, its conditions and the notes it reads.
The seat opens at a level as a teammate's seat does (ticket 993): `standard` when no `--level` is given, and the
level picks the model and effort from Settings > Levels (`deep` for a hard task, `light` for routine work). A role
with a model of its own keeps it, whatever the level. `--effort` sets the seat's effort instead of the level's (also on a
role with its own model); one that is not in that agent's and model's effort list (Claude: low, medium, high, xhigh,
max) is refused and nothing starts. The line it prints names the model and effort the seat started
on ("started Builder · fix (…) on task …, on Sonnet").
Settings > Model routing > Advanced can fix every Builder and Reviewer seat to one level or set an upper
limit; a `--level` beyond the limit opens at the limit and the command prints one more line saying so. A seat that does
not write (a Reviewer) never opens below the level the task's Builder opened at; a Reviewer role with its own model keeps
it, and `nunchiro task show` prints a note line that the floor could not apply.
`--account <label>` (ticket 1120) starts the seat on that agent account (its config folder, as `session start --account`).
Without it the seat starts on the place's account (`task account`), else on the lead's own. A label that is no account of
the role's agent is refused with the list of its labels. A lead may name only its own account or the place's account the
user set; any other is refused (ACCOUNTPICK). The printed line and the seat line of `task show` and `task list` name the
account ("on Opus · high · official", "seat: … (…, running, on official)"). When called inside a session (`NUNCHIRO_TOKEN` set), `task staff` prints a `next: <text>` line last with the same turn-ending guidance as `agent start` (absent outside a session).

### `nunchiro task release <id> [--role <name>] [--path <worktree>] [--project DIR]`
Coordinator or owner only (depth-checked and rechecked under the commit lock). Marks an open task ready so an existing free local builder in the same project can take it with `nunchiro board next`. Optionally names the role (default `builder`) and a managed `--path <worktree>`. Refuses closed tasks, owner-custody tasks, tasks with an open start breaker, cards deferred to Not now on the project road, or a project whose road has unresolved damage or `.aside` files.

### `nunchiro task unrelease <id> [--project DIR]`
Coordinator or owner only (depth-checked and rechecked under the commit lock). Clears the Ready mark on an open task so free builders no longer take it.

### `nunchiro task settle [<id>] --outcome done|failed|blocked [--note "<one line>"] [--request <id>]`
Records an explicit outcome `Signal` (`done`, `failed`, or `blocked`) on the item (or the calling seat's open item when `<id>` is omitted), redacting secrets from `--note` before writing to `ledger.json`, bumping `seq`, and enqueueing an atomic owed wake. Passing `--request <id>` makes retries idempotent (returning the existing item without bumping `seq` or emitting a duplicate owed wake). Also exposed as the `task_settle` MCP tool in `nunchiro mcp` (with optional `request` parameter).

### `nunchiro task review <id> [--kind claude|codex|acp:<name>] [--level light|standard|deep] [--note "<author claim>"]`
Any session in the place (including the writer) or the owner may request an independent review. Starts one read-only seat with `briefed_by = core`, composes the brief from the item record and `~/.nunchiro/skills/orchestration/review.md` (before the built-in copy), quotes the words of the task's package as the worker gets them, or says that the task holds none of the user that the core checked, fences the title, the acceptance lines, these words and any writer note inside `<<< >>>` as data, enforces level floor >= writer's level, and prefers another model family with pre-flight without blocking. A skill that stops the start is named with its reason (`skill_scope_invalid: the skill "<name>" cannot be used here: <reason>`).

### `nunchiro task wait <id> --on pr:<n>|item:<id>|until:<time>|other --note "<1..200 chars>" [--goal|--now|--next "<text>"]...`
Records an open external wait on the item with a required 1..=200 char note (redacted before write). The same command writes the lines of the card (see `task note`).

### `nunchiro task note <id> "<what was chosen, and why>"`
Adds a note to the card: what was chosen, why, and who chose. A task holds at most 10 notes of 400 stored bytes each; a longer one is cut, and an 11th is refused. No note changes, replaces or removes another. The owner, the present lead of the place and every seat of the task on this Mac may add one, while the task is open.

The card also has three lines: `--goal` (why the work is done), `--now` (where it stands) and `--next` (what comes next), of at most 640 stored bytes each. `task new`, `wait`, `settle`, `ask`, `assign` and `review` write them, for the owner and the present lead only. A missing flag leaves its line as it is, and an empty text removes it. Each line and note keeps its own writer and time; secrets are masked before the write. A text whose writer had read outside content says so, and `task show` passes that mark on to the session that reads it. `task list` and `board list` give a session no lines or notes; a command that replies with one task, such as `board claim --json`, gives them and passes the mark on as `task show` does. They are for people: no check, merge or close reads them. When the ledger file is full, the lines and notes of closed tasks go first, oldest first; whole closed tasks go only after that, and never one that an open task waits for. If the open tasks and remaining data exceed 4 MiB, the ledger refuses the write.

### `nunchiro task resume <id>`
Clears the open external wait on the item and bumps `seq`.

### `nunchiro task ask <id> "<question>" [--accept "<option>"]...`
Records an open owner question on the item (redacting secrets before write) and raises one Decision card for the owner.
It goes to the owner also while the project has a live Lead: only a question of the agent's question tool goes to the
Lead first (see "Lead first" above).

### `nunchiro task answer <id> --ask <ask-id> "<answer>"`
Owner-only. Answers the open ask matching `<ask-id>`, clears the ask and its Decision card, and enqueues an atomic owed wake. Refused with `item_changed` if `<ask-id>` is stale or no ask is open.
For a task question, this command and Decisions save your answer, the question and the date together. The card and `task show` display the latest four answers separately from the ten ordinary notes. Each pair has 400 bytes of text. The answer gets up to 355 bytes and the question uses the space left after the separator.
Answers to the Lead's own question tool, questions routed through the Lead, and policy, breaker and failover prompts stay out. Older cores that support task notes count answers toward the ten-note limit. Versions predating task notes can discard them on write.
An id `lf-<uuid>` answers the card of a question of the agent's question tool that went to the Lead first, also on a
closed task; the text holds at most 500 characters. That card stands beside the item's own question.

### `nunchiro task link <id> pr:<owner/repo#n>|file:<path>|url:<url>`
Attaches a deduplicated link to the item (up to 64 links; URL credentials are redacted before write).

### `nunchiro task unlink <id> <n>`
Removes the 1-based `<n>`th link from the item and bumps `seq`.

### `nunchiro task take <id>`
Owner-only. Takes workspace custody of the item (`custody.holder = owner`) and wakes the active writer/coordinator with one fact line.

### `nunchiro task hand <id> --to <seat>|<teammate>|new`
Owner-only. Hands workspace custody back to a live seat, teammate, or `new` (which starts a fresh writing Builder seat in the item's place/worktree using the Builder role's default kind), preserving links, history, and status and waking the receiver with the item's links.

### `nunchiro task profile interactive --project DIR`
Owner-only. Work modes (`interactive`, `classic`, `unattended`) are gone: the core starts no review, sends no findings on,
closes no seat and replaces no writer by itself. `interactive` is the only word left. It removes the mode and its rows
that an older version stored for the project, and its answer names only what ends. Every other word is refused.

A stored `unattended` still holds two limits until you clear it: an agent's close needs the core's receipt, and a
request that nobody answers is refused after 10 minutes. Both are also settings of their own (`proof = core` and
`deny_after_min`), and your own value stays when you clear the mode. A stored `classic` holds nothing. `[[policy]]` rows
in `.nunchiro/playbook.toml` say nothing any more.

A writer that an older version stopped and did not replace is not replaced by the core. Two minutes after its stop the
task shows a card that says so, unless you hold the task. Then the Lead or you start the next writer. Until then
`task staff` holds that writer to the mode of the stopped one. With the watch off (`orch.kernel`) the card does not come.

**The refusal by time.** `deny_after_min = N` (1 to 1440) in the table `[unattended]` of `.nunchiro/playbook.toml` starts
it, once you say yes on the Decisions card, and starts nothing else. After N minutes without an answer, a waiting
permission or outward request of any session in the project is refused, also in a session that you work in by hand. The
agent hears "No one is here to approve this. Use another way, or settle as blocked." Without a value nothing is refused,
except under a stored `unattended`. It needs `auto_advance = true` and the watch (`orch.kernel` not `off`).

For an outward request (Publish, Send mail and the like), first the project's room gets a line with the kind of action,
the program when it is known, and the task's number, never a session's name; then the agent hears that the action is
still not allowed and goes on with other work. Without that line nothing is refused, a prompt that is only on the
agent's screen stays, and nothing is ever allowed by time. Such a request of a Claude session waits for you also while no
window is open, at most four at once; they take none of the places in which requests with an open window wait.

The refusal never denies an Outbox card, a plan, a change of an ACP agent's mode, a question, a dialog, folder trust, a
sign-in, a merge card or a request of a task that you took.

### `nunchiro task policy list [--project DIR]`
Owner-only. Prints for the project, or for every project with stored rules, the time after which a waiting permission or
outward request is refused, whether an agent's close needs the core's receipt, and the old mode `unattended` where one of
the two comes from it. When nothing is refused because auto-advance or the watch is off, it says so.

### `nunchiro task prove <id>`
Runs the place's configured judge in the `judge.rs` sandbox at the item's current clean revision (off the ledger lock) and atomically stores `Receipt { by: Core }` on the item. Required before agent closes when the place rule `proof` is set to `core`.

### `nunchiro task pass`
`nunchiro task pass ["<note>"] [--task <id>]` and `nunchiro task changes "<what must change>" [--task <id>]` record
a review of the files as they are now. A reviewer needs a read-only verdict seat and a delivered `task review` brief for the current
revision. The owner can also review directly. The review holds for that revision only: after any edit the task reads `review` again. A note keeps its
lines, up to 4,000 characters: `task list` shows its first line, `task show <id>` and `--json` the whole note.

### `nunchiro task learn "<a lesson in one line>"`
`nunchiro task learn "<a lesson in one line>" [--evidence "<what shows it>" [--happened "<the proof>" --if-kept "<what then can change>" --if-not "<what then can happen>"]] [--cites <file>] [--task <id>]`. A seat
of the task or its lead proposes a lesson. It waits in `notes.json`, beside the notes, with the seat, its model family
and whether the seat had read outside content. No brief and no `note list` has it. The merge card shows the newest two
of its task. A lesson becomes a note only if the user keeps it there, and then it no longer waits. It also goes when its
task is dropped; a merged or closed task keeps its lessons waiting. The text and the evidence hold at most 300
characters each. A proposal is refused, with the reason, when the same words already wait for the same task, when the
list is full (200 lessons or 1 MB), when the user answered these words this week, or when the file cannot be read; the
task closes all the same.

`--happened`, `--if-kept` and `--if-not` explain the lesson to the user on the card, in place of the evidence. Write them
in plain words for a reader who does not know the code. `--happened` states the concrete proof: what failed, what was
seen. The other two say "can" where the effect is not sure. Give all three, with `--evidence`, or none; each holds at
most 160 characters, and a longer or a blank one is refused, not cut. Without them the lesson is stored, and the command
tells a session how to add them: the same words for the same task, now with the three, from the same session, fill them
in once, until the user has answered the lesson, also when a week already shows it. When the seat read outside content
between the two commands, a lesson without that mark gets it.
`nunchiro task lessons` prints them after the evidence. No brief and no note has them.

Once a week the core chooses up to five waiting lessons of each project, first those that were never chosen, for the user
to keep or not. They are one card for each project in Decisions. Only the Nunchiro window on this Mac may answer, undo
or close them: no command, no session and no paired phone can. A lesson without an answer waits. "Not
now" hides the card until the project's next week is chosen, and answers nothing.

Before the first waiting lesson, the file as it was is copied once to `notes.json.before-waiting`. An older app reads
the file too, but when it changes a note, it drops the lessons that wait. An app that knows them but not the three parts
drops only the parts, and the card shows the evidence.

### `nunchiro task lessons`
`nunchiro task lessons [--project DIR]` lists the lessons that wait in this place, oldest first; the user without
`--project` reads those of every project. "not known" means that the core cannot tell. Lessons that an older app left on
a task stay there and are kept from its merge card: one line per task names them, with "on the task".

### `nunchiro task way auto|always|manual`
`nunchiro task way auto|always|manual --project DIR` sets the project's review policy. Only the owner can change it.
Auto is the default. With Always, a fresh reviewer must approve the current revision. The older words `team` and `strict` also mean Always.

Auto requires review for risky changes, including edits to existing tests or files used by the judge, large changes,
and work without a judge. For other changes, run `nunchiro task prove <id>`. The core must run the current judge
on the exact commit. A receipt typed by a seat cannot replace that run.

Manual (also `solo`) always shows a merge card. The owner decides whether to accept unreviewed work.
In every mode, changes above five files or 80 lines, protected paths, requested reviews and outstanding
changes from a review require a reviewer. This includes commits on the project checkout during a task.

### `nunchiro task ask-merge`
`nunchiro task ask-merge <id>` checks the review policy for the current commits. Commit pending edits first.
When a card is required, the lead receives the owner's answer in the room. Otherwise the command returns the
route allowed by the project's merge rules. Approval covers only the exact commits named in the answer.

### `nunchiro task done`
`nunchiro task done <id> [--receipt "<sha> · <command> · <result>"]` closes a task whose outcome was accepted; `nunchiro task drop <id> [--receipt "<sha> · <command> · <result>"]` gives it up (its proposed lessons go with it, and its worktree is kept). Agent closes run the three-step close guard (refreshing linked PRs off-lock, refusing concurrent `item_changed` and missing `proof = core` receipts, and refusing open work by default under `orch.close_guard = "enforce"` or warning when explicitly set to `"warn"`); owner closes are never refused and surface any open work as one confirm line. An agent marking work done must also satisfy the project's review policy.

### `nunchiro task seats ask|edits|auto`
`nunchiro task seats ask|edits|auto --project DIR` (owner only; the older word `grant` still works) sets what a place's
seats may do without asking: `ask` asks before each edit and command, `edits` edits files without asking while commands
still ask, `auto` runs the seats in auto mode. A seat never gets more than the session that starts it: a Claude or Codex
seat of a task with a running lead takes the lower of this setting and the lead's mode, also after `task hand --to new`.
There the limit of the old writer holds too (as it does for `task staff` while a writer stopped by an older version still awaits replacement), and a lead that is lowered after the decision does not change the new writer. `auto` never reaches full access, and no seat below full access starts with a skip or bypass flag. A new place starts at `auto` (existing places keep their stored setting).

### `nunchiro task package`
`nunchiro task package <id> quote "<words, exactly>" --who "<who said it>" --when "<when>" [--image <attached image>]... |
unquote <n> | background "<your text>" | see "<what the user will see>" | shown <n> | approve <n> |
link <path or URL> --kind mockup|doc|code|url [--approved] | unlink <n>` (ticket 1095) fills the task's work package:
the quoted lines of the conversation, the lead's background, the lines the user will see, and the linked mockups,
documents, code and URLs. Only the place's lead seat and the user fill a package; a closed task's package is kept as it is.
A quote is never edited: a wrong line is removed with `unquote` and the right one added. The core marks a quote as the
user's own words only when it is one whole message (or the whole text between two quoted blocks of it) that the user typed
to this lead in the window; whitespace and case do not count. Every other quote of a lead is kept and sent with "Not checked by
Nunchiro", also one that is added after a restart of the core or that is a part of a message. A quote that the user adds
reads "Added by the user, said by" and its `--who`. Only the user marks a
you-will-see line (`approve`) or a mockup link (`--approved`) as approved; a lead is refused and asks the user.
The package reaches a seat's first prompt through `task staff --prompt`. A line of the core separates it from the prompt's own
text, also when the package is empty. The review message of a Reviewer that the core
starts carries the same quotes, lines and links with the same marks. When one text of the package holds a
private key or a part of one, that message leaves the whole package out and says so; the seat's first prompt still carries it. Each you-will-see line and each link says
whether the user approved it; for a mockup the message also asks the Reviewer to compare the result with it. When that message is over 65,520 bytes, the longer of the author's
note and the review instructions is cut first; the links stay.

### `nunchiro task auto on|off`
`nunchiro task auto on|off --project DIR` (ticket 1081, on by default) is one more owner's choice for a place. On, the core nudges a seat of an open task once
when it stalls (a queued message older than 5 minutes, or 20 minutes quiet with no done report), asks the user on a
card when it is still stalled 5 minutes later, and tells the lead every 10 minutes what waits; `task list` and `task show`
print each stalled seat, what waits, and a running seat's last activity.

It starts no Reviewer and sends no findings on: the lead does (`task review`, `agent send`).

### `nunchiro task account <label>|own`
`nunchiro task account <label>|own --project DIR` (ticket 1120) is the owner's choice of the agent account a place's seats
start on: the lead's `task staff` without `--account` and the core's own Reviewer alike, each on its agent's account of
that label (a seat of an agent with no account by that label runs on the lead's own). `own` goes back to the lead's own
account. An unknown label is refused with the list. A lead is refused and asks the user; the lead hears the change in
its room. With it set, a session of that place may start sessions on that account as on its own.

### `nunchiro task merge-ask on|off`
`nunchiro task merge-ask on|off --project DIR` (off by default) is the owner's "Task work: ask me": a merge card before
task work merges into the coordinator's working branch. With this off and the policy set to Always or Auto, `nunchiro task ask-merge <id>` on approved, committed work
raises no card while the project's checkout is on a named branch that is not the default one (`task default-branch`,
below): it tells the coordinator to merge exactly the approved commit there. A detached HEAD always asks. A session is
refused; the coordinator hears the change in its room. Changing this rule, "Into main: ask me", the judge, the default branch, the review policy or the protected paths clears every no-card
yes the old rules gave on the place's open tasks (a yes on a card stays), and a stored no-card yes is said again only
while the rules in force still give that route (the checkout may be on another branch since).

### `nunchiro task default-branch <name>|""`
`nunchiro task default-branch <name> --project DIR` names the project's default branch. It is the owner's alone: a session
asking it is refused. The name must be a local branch; `""` names none. The core keeps it in its own home. Until it is
named, and while no local branch has that name, every checked-out branch counts as the default one, so "Into main: ask
me" decides. Named, another branch is a working branch ("Task work: ask me") unless it is `main`, `master`, origin's
default (`origin/HEAD`) or a value of git's `init.defaultBranch`: what git says can only add a branch that counts as
the default one, never take the named one's place. A tag never counts as a branch.

### `nunchiro task default-machine <alias>|this-mac|""`
`nunchiro task default-machine <alias> --project DIR` sets the project's default target machine for delegated and
staffed workers. It is owner-only: a session asking it is refused. `""` or `this-mac` resets the default to This Mac;
a named alias must already be configured or remembered on this Mac and must have a folder mapped for the project
(`nunchiro projects folders`), or the command is refused. Host-local SSH aliases are never written to the
project's `playbook.toml`. When a paired machine is removed, any project referencing it resets to This Mac with a
single digest notice.

### `nunchiro task main-ask on|off | merge-rule default|every|never | coordinator <session id>|""`
### The place's rules (Settings > Projects > a project > Lead and rules)
`nunchiro task <rule> <value> --project DIR` sets one of the owner's rules for a place. Every rule is the owner's alone:
a session asking any of them is refused. Settings writes them to `.nunchiro/playbook.toml` in the project; an edit made
to that file outside Settings changes nothing until the owner says Apply on its Decisions card (Keep my rules writes the
file back). Settings shows `main-ask` ("Into main: ask me") and `merge-ask` ("Task work: ask me") as one control, "Ask me
before a merge", and sets both with `merge-rule`. `.nunchiro/playbook.toml` and the project notes (exactly `.nunchiro/notes/decisions.md`, `roadmap.md`
and `progress.md`) are the only files of the project a clean check (the automatic pull, a judge's tree) leaves aside.
- `main-ask on|off` (on): "Into main: ask me". On, every merge into the default branch takes the owner's card. Off, the
  review must still have passed and the place must have a judge (the one set with `judge` below, else the project's
  test command): with none the owner's card stays and says that no test command is set for this place. The core runs
  the judge first, in each of the task's worktrees (with their installed
  dependencies), which must be exactly the reviewed commit with no uncommitted change before and after the run, and
  which must not hold the core's home or a credential store. Its sandbox writes only in that worktree, the temp folders
  and the build caches' data folders (`~/.cargo/registry`, `~/.cargo/git`, `~/.gradle/caches`, `~/.m2/repository`,
  `~/.npm`, `~/Library/pnpm/store`, `~/Library/Caches`, and `CARGO_TARGET_DIR` outside the home's dot folders) and reads
  neither the core's home, any `core.token`, nor the credential stores; a denied write is named in the
  refusal. It runs in a session of its own, never with the owner's authority (a call from it, or from any process it
  started, is refused), and every process it started is killed when it ends. A failing or timed-out judge, or files
  that changed while it ran, refuse the merge; the core keeps the last 64 KB of its output in its `judge/<task>.log`. Then a repository with a remote on a
  host goes into the default branch through a pull request and its green checks, never a direct push. One with no
  remote merges locally. One whose remotes are all folders on this Mac (a path or a `file://` URL; push URLs and
  `insteadOf` rewrites count; a URL the core cannot place, a branch or push default that names a URL instead of a
  remote, and a remote with a `vcs` helper count as a host) merges locally too, and its lead is told never to push the
  default branch. The core remembers, in its own home, that a project had a remote on a host: when that remote is
  later gone or turned into a folder, the rule gives no local merge; the owner's card stays and says so, and the
  owner's yes on it is the way through. Any remote on a host counts as "changes only through pull requests": the core
  does not read the host's branch rules.
- `merge-rule default|every|never` (default): "Ask me before a merge", which sets `main-ask` and `merge-ask` in one
  write. `default`: on and off; `every`: on and on; `never`: off and off.
- `coordinator <session id>` or `""`: the session that coordinates the place (`""`: none; the place's lead bot then
  coordinates, as it did before the setting). A session cannot close the coordinator (`nunchiro session close`),
  itself included: only the owner's close of that session clears the choice. The running workers of the session that
  led before stay with it until they end; both sessions read that in the room. In the answer of `task list --json` to a
  session, `place.coordinator` is the running session that leads now, a bot's seat too, and is left out when none does.
- `judge "<command>"`, `""` (none) or `default` (the project's test command: `cargo test`, and `pnpm test` or `npm test`
  for a package.json with a test script). The project's test command is read from the manifests committed on the
  branch the work goes into (the checked-out default branch): a manifest that is only in the working tree, or only on
  another branch such as the task's own, names none. An agent that can commit on the local default branch can still
  put a manifest there; only a judge the owner set is out of an agent's reach.
- `review-paths "<path>"` (one per line, inside the project; none by default): `task ask-merge` refuses work that
  touches one until a Reviewer passed those files, whatever the way of working.
- `small-fixes on|off` (on).
- `reviewer-family on|off` (on): the Reviewer the core starts runs on another model family than the task's writer
  (Codex for work Claude wrote, Claude for Codex's) when one is signed in (the account picked for new sessions of that
  agent, or its own sign-in once checked) and already trusted in the folder the Reviewer starts in. Otherwise staffing refuses the review.
  Sign in to a second provider and trust the folder, or explicitly turn off cross-family review for this project. A writer never reviews its own task.
- `heavy auto|one` (auto): heavy work on this Mac. Every seat's builds and test suites already wait in one line for a
  free slot (`machines set this --heavy`, one under memory pressure); `one` also keeps this place to one such job at a time.
- `unattended card|act` (card): before a goal run, the coordinator's direction (`nunchiro task direction`) waits on a
  card for the owner's Start (`card`), or the run starts at once and the direction is its report (`act`).
- `run-budget`, `day-budget`, `turn-budget` and `context-handover` were removed. The CLI still accepts them, changes
  nothing, prints a removal note to stderr, and exits 0. A Lead is replaced only when you press it in the window.

### `nunchiro task direction "<goal>"`
### `nunchiro task direction-start <id>`
### `nunchiro task goal-done`
`nunchiro task direction "<goal>" [--accept "<what done means>"]... [--due HH:MM]` (the coordinator) drafts a goal run's
direction. While it waits for the owner's Start, and once its stop time came, no seat starts for the run (`task staff`,
`task assign`, a teammate's open and the core's own Reviewers alike). Only the owner starts it, from the card (with its
edited goal, done lines, stop time and judge) or with `nunchiro task direction-start <id> --project DIR` as `task list
--json` shows it; a direction the coordinator drafted again since is refused. The judge is resolved and kept with the
run at its Start.

Every commit on the checkout's first-parent line must be reviewed work, whenever it was made: its tree is a plain
merge of its first parent with a task commit a yes let merge (a `--no-ff` merge, a squash merge or a fast-forward to
it). The owner's yes on a merge card counts on any branch; a yes the rules gave with no card counts only on the branch
it named, so work the rules let into a working branch is not reviewed work on main (and with a detached HEAD no such
yes counts). The coordinator's own small fixes go on a branch and merge like task work. The place keeps the commit the owner
last accepted: naming the coordinator accepts the checkout as it is, and so does a goal run's Start. The card lists the
commits since then that are not reviewed work ("N commits since you last looked were not reviewed"); Start accepts
them, and is refused once the checkout moved after the card was drafted ("draft again"). `nunchiro task goal-done`
(the coordinator) ends the run: the core first checks every commit since the accepted one (under act, then report,
commits that were there before the run count too), refuses and names the first that is not reviewed work (the owner
can then end the run with `task direction-drop`, or accept them by starting the next run from its card), runs the judge
on the project's committed checkout (as for a merge into main), refuses while it fails, and keeps the commit it passed
on. With no judge, `goal-done` raises the owner's card, and only the owner's yes ends the run. The owner drops a
direction with `nunchiro task direction-drop --project DIR`; a run under way, stopped or not, is never replaced by a
new draft before that.

A place with no such commit yet (one only its lead bot coordinated) has nothing to check from: a run waits on a card
there even under act, then report, and its Start accepts the checkout as it is.

The judge writes only in its tree (never `.git`), the temp folders, `CARGO_TARGET_DIR` and the download caches tools
check by hash (cargo's registry cache and index and git db, npm's cache). A build that writes Gradle's or Maven's
cache, the pnpm store or `~/Library/Caches` fails under it, on purpose: those hold code that runs later outside the
sandbox. Point such a judge command at a cache inside the tree instead.

The end is only as strong as the reviews behind those yeses. With "Task work: ask me" off (`task merge-ask off`), or
"Into main: ask me" off for a checkout on the default branch, the yes comes from the owner's rules once an agent's
reviewer seat passed the work, so a goal run's end rests on agent reviews; turn them on to approve each merge
yourself.

### `nunchiro task decide "<the decision>" --who "<the user's words>"`
The coordinator adds one line to the project notes' decisions (`.nunchiro/notes/decisions.md`). `--who` quotes the
user's own words as the user typed them to this session in the window's composer: a run of at least 6 whole words of
one message (whitespace and case aside), never a short reply such as "ok" or "ship it", never lines the user quoted
(`> `, the Quote button) and never a fork's handoff preview. The core refuses a decision it cannot find them for, and
writes the source itself with the words quoted ("you, in <session>: “…”"); the decision's text is the coordinator's
summary, and the tab and the brief show it beside the user's words. The user's own shell writes "you". The notes start
at a place's first handover or when the user asks to design first; before that there is nowhere to write.

The core's own record of every line it writes (date, words, source, quoted words, line hash) is kept in its home, one
file per place; the Markdown files are an export of it. A line in `decisions.md` the record does not hold shows as
"edited in the file", never as the user's, a recorded line whose words were changed shows as changed, and a recorded
line no longer in the file shows as removed; the coordinator's brief says which is which. The core only ever adds a line at the end of a file; a file it cannot read,
or one over 256 KiB, is left alone and the write is refused. The start line's Undo deletes the three files only while
each still holds exactly what the core wrote, and only until the core writes to them again; after an Undo no handover
starts them again until the place's menu says Turn on.

### `nunchiro task roadmap "1. <milestone> · <status>"`
For projects without a Board roadmap, the coordinator can update `.nunchiro/notes/roadmap.md` with
one `N. Title · status` per line. Activity records the change and offers Undo for 24 hours.
The user's own shell writes the file directly. A changed or unreadable file stays in place.

Once the Board has a roadmap, use `nunchiro task road --project DIR show`. New legacy writes stop.
Earlier Undo actions still check the recorded contents. Wait for outstanding Undo actions to expire
before moving the file.

To check an import, run `python3 -B scripts/check-roadmap-import.py --roadmap FILE --road-json PLAN`
with saved JSON from `task road show`. Alternatively, replace `--road-json PLAN` with
`--home DATA_DIR --project DIR` for an offline data folder. The check is read-only. It lists
unmatched entries by line. Similar names are hints only. Use `--map FILE` for confirmed renames,
one `old title => card_id` per line.

For the standard project notes file only, add `--archive` to the offline command to check again
and move it to `.nunchiro/notes/roadmap-archive/roadmap.md`. Each entry needs a distinct card.
An unrecognized line or an existing archive stops the move. Keep the project and data folder
idle throughout the check and move.

### `nunchiro task design-ask "<one question>" --accept "<option>"...`
While the user designs first (the user's own "design it with me first", "design this with me first" or "let's design
it first" to the coordinator in the window, not negated and not in quotes or code), no session of the place starts,
whichever coordinator session asks, and no task a lead hands to an open seat goes in; the mode is the place's, so a
turnover keeps it. The
coordinator asks one question at a time, with one to four options, on a card in its chat. The answer goes to the
decisions ("your card") and back to the coordinator; Tell me more goes to the coordinator only.

### `nunchiro task design-approve | just-do-it --project DIR`
The user's alone: approve the direction (a decision is written) or drop design first. Sessions of the place may start
again, and the coordinator hears it. The window's design-first line has the same two buttons.

### `nunchiro note list`
The notes this session reads: about the user, its role's, and its project's (the owner's shell: every note). Notes
are lessons the user accepted; only the user keeps, edits and removes them (the merge card, the week's lessons in
Decisions, Settings > Notes).

### `nunchiro role list`
`nunchiro role list` prints the user's roles (Builder and Reviewer exist with no setup). A role is a label on a
Builder or Reviewer seat that only the user adds, in Settings; a lead's proposal of a new role is retired.

A role can carry skills of the user's own: up to 3 "always" and 8 "when needed", chosen only in the window (in
Settings; `role_skills`), never by a command, a project's file or an agent. The core keeps a copy of
each text by its hash, so a later change of the source changes nothing. Each session that takes a seat in the role gets the "always" texts and one
line for each other skill in front of its first message, once: a worker, a reviewer, a replacement and a new worker after
a hand-off to one. After a change of account or of the agent, a new conversation gets the same texts again. They are
words of a message and give no right, tool or folder. When a kept copy was changed or cannot be read, or the message is
too long together with the texts, the message waits in the queue with the reason (`send_waits`) and goes after the user
chose the skills again; a start by `task staff` or `task review` is refused before a process runs. A review brief that
does not fit into 64 KiB together with the skills is shortened, as a brief over 64 KiB is today. A command (`!…`, or
`/name` with no second `/` in its first word) goes in as it is, and so do keys typed directly in the terminal (also
`session send-text`); the texts then go with the next message that is a row in the queue. After `/clear` the new
conversation gets the texts again, after `/compact` it does not.

`agent start --preset <name> --item <id>` takes the seat in that role, with its skills. The skills stay on this Mac and go
with a seat: a start on another machine or without `--item` says in `role_skills` of its reply that the worker has none.
The window of the user's other Mac can show which skills Builder, Reviewer and Scout carry (`role_skills_seen`), without
a text, a hash or a path, and cannot change them.

### `nunchiro bot templates [--json]`
Lists shipped pure-data starter templates with their subject (`work`, `code`, `content`, `research`, `life` or `money`), reach ceiling, and parts.

### `nunchiro bot install <key-or-dir> [--project <dir>] [--json]`
Validates a starter template or folder and stages one approval card in Decisions.

### `nunchiro bot import <dir> [--project <dir>] [--json]`
Reads only `<dir>/SOUL.md` (plain text, at most 16 KiB, no symlinks) and the group of the bot in `<dir>/group.json` (at most 1 KiB, no symlinks), lists every other entry in the folder as dropped without opening files, and stages an inert approval card in Decisions (`seat = "none"`, zero reach). Confirming an imported card requires explicit review confirmation on the Mac card. The card names the own group that the bot came from; an import makes no group.

### `nunchiro bot export <bot> <out-dir> [--with-memory]`
Writes a bot's declarative `bot.toml`, `SOUL.md` and, when it has a group, `group.json` into a new or empty `<out-dir>` without overwriting files or following symlinks. Memory is excluded by default; `--with-memory` exports `MEMORY.md` and `memory/*.md` and is only allowed from the owner's own shell on this Mac.

### `nunchiro bot offer "<name>" --job "<one sentence>" --why "<what you counted>"`
For a bot's own session (the seat of a teammate, a lead included): when the same kind of work keeps coming back and
no teammate's job covers it, the bot offers the user a new bot for it. `--why` says what it counted ("3 of the last 5
tasks were release notes"). The user gets a card with the name, the job and the reason; nothing is made before
their yes, which makes the bot in the offering bot's place (its project, or Home) with no seat. A second offer of the
same name replaces the first card. Refused to any other caller ("only a bot offers a bot"), without a reason, for
a name a teammate of the place already has, and when the name, the job or the reason has a hidden character (one the
card would not show, such as a zero-width space, a tag character or a variation selector): the user reads on the
card all of what the new bot gets as its job. A line break or a tab is fine; the card shows the text as one line.

### `nunchiro bot face propose [bot] (<file> | --file <path> | --accent <word> --extra <word>)`
For a bot's own session: proposes a custom portrait for `<bot>` (by id or name, or the caller's own bot when omitted).
Pass either `--file <path>` (a local PNG, JPEG, HEIC, or WebP file at most 10 MiB; SVG and URLs are refused) or
`--accent <word> --extra <word>` from the closed portrait word lists. The core sanitizes any image inside a sandbox
into a 256x256 metadata-free PNG, stages it privately, and shows an owner preview card; nothing is written to the
bot's sidecar files before the owner approves.

## Schedules

Ticket 993. A schedule starts a session, or wakes a teammate with a task, at a set local time: once, every day, or
on days of the week. The user makes, edits, pauses, runs and removes schedules in the window (the Schedules widget).
From a session, only the seat of a place's lead reads them, and what it proposes is a card for the user: the core
stores nothing before the user's yes. A session that is doing a scheduled run (until the user speaks to it) cannot
propose or change schedules.

### `nunchiro schedule list [--json]`
In the user's shell: every schedule. In the seat of a place's lead: the schedules of its place (a teammate's schedule
belongs to the place the teammate is in; any other to the folder it runs in); the Home lead reads all. Any other
session is refused ("operation not granted"). Each schedule prints as its id, who and when in words, the task in one
line, then when it runs next (`off` when paused; a once schedule that ran stays listed, off, until the user removes
or edits it) and how its last run ended (`finished`, `waits for the user`,
`failed` with the reason, `still working`, or `never ran`). `--json` prints the core's rows: `id`, `run`, `at`,
`daily`, `days` (0 Sunday to 6 Saturday; absent: every day), `paused`, `next_ms` and `last` (`session`, `at`,
`result`: `finished` | `needs_you` | `failed`, `reason`).

### `nunchiro schedule set <id> --precheck "<command>"`
Owner-only, refused inside any session. Each run of the schedule first runs `<command>` (one line, at most 300
characters; `""` clears it) in the judge sandbox at the project's committed HEAD, for at most 60 seconds. A non-zero
exit, a timeout or a dirty checkout records the run as skipped (`skipped_precheck: <why>`) and starts no agent. The
precheck is inside the schedule's integrity code: a hand edit of the file that changes it stops all schedules.

### `nunchiro schedule propose --who <teammate> --when "<when>" --task "<text>" [--level light|standard|deep]`
For a place's lead: asks the user, on a card with one sentence ("Lister · Every day 9:00 PM · Haiku: sort the
mail": the model and effort the level starts, ticket 994) and Add / Not now, to schedule a teammate of the lead's own place. `--when` is `daily HH:MM`,
`weekdays HH:MM`, `weekly <day> HH:MM` (a day's name or its first three letters) or `once YYYY-MM-DD HH:MM`, in the
user's local time. `--level` is the level the teammate's seat opens at for this task (see `team open`; default light, as a schedule
made by hand starts). A schedule for a teammate that leads its place stores no level: its run never replaces the
lead's seat (the task goes into the open seat as it is, or the seat opens by the lead's own level rule), and the
card's sentence shows that level. The proposal
is checked as the user's own add is (the teammate, the time, a date still to come, a task of 1 to 4000 characters), so
a refusal comes at once and a card can always be applied. The answer arrives as one line in the lead's room.

### `nunchiro schedule change <id> pause|resume|remove`
For a place's lead: asks the user on a card (Pause, Resume or Remove / Not now) to change a schedule the lead may
read. A resumed schedule runs at its next time from then, never for a time it missed while it was off.

## Routines

Zero-token diff-aware `alongside` routines backed by an HMAC-SHA256 sealed sidecar
(`<home>/schedule/alongside.json`) under `schedule.key`. Legacy `schedules.json` remains unchanged.
Before waking a scheduled seat, the routine computes a canonical SHA-256 hash over its configured
built-in input sources (`digest`, `loops`, `outbox`, `schedule_failures`, `prs`, `calendar:today`,
`calendar:tomorrow`, `reminders:due`). When nothing changed within `min_force_hours` (default 24h),
the run skips with zero tokens; when records change, only the keyed diff (and any stale sources whose
fetch failed) is passed to the scheduled seat. Mutations (`set`, `clear`) are owner-only.

### `nunchiro routine list [--json]`
Lists alongside routines and their latest check status (skip count, wake count, cached items, stale
sources). Owner sees all routines; a place's lead sees routines scoped to its reachable schedules.

### `nunchiro routine status <entry-id> [--json]`
Inspects one schedule's alongside routine configuration, last input hash, diff counts, skip/wake
counters, and any stale input sources.

### `nunchiro routine set <entry-id> --inputs <source,...> [--mode alongside|standard] [--page <id>] [--min-force-hours <hours>]`
Owner-only: creates or updates an HMAC-sealed alongside configuration for an existing schedule
entry. Refused to agents, leads, session tokens, remote forwarding, and browser clients.

### `nunchiro routine clear <entry-id>`
Owner-only: removes the alongside configuration and runtime state for a schedule entry so it runs
as a standard schedule.

## Pages

Built-in pages a bot writes for the user (`<home>/pages/<id>/`): one of six templates (`brief`, `loops`, `spend`,
`list`, `report`, `fleet`) filled with plain text and keyed items. A page is a view, never an authority: the window
shows bot text as text only, every number on a `brief` or `loops` page is counted by the core, and every button is the
existing control (a `card:` item shows the Decisions card itself).

### `nunchiro page list [--json]`
Lists the stored pages, newest first: id, title, template, the bot that owns it, its place (`home`, or the project's
full path; a page from an older version may show the folder's name until its bot next updates it), and what the last put
changed (new, changed and gone items, by key). From a bot's session it lists only that bot's pages; a session that is
no bot's seat lists none.

### `nunchiro page show <id> [--json]`
Shows one page. For the owner, a `brief` page adds the core's counts (waiting decisions, open loops and how many are
overdue, routines due in the next 24 hours, routines whose last run failed) and a `loops` page adds the open loops.
An agent reads only its own bot's pages, and only the page's own text and items.

### `nunchiro page put <id> --template <t> --title <title> --file <data.json>`
From a bot's session: writes the page. `<id>` is 1 to 40 lowercase letters, digits or single hyphens. The file is
`{"summary"?: text, "items": [{"key", "title", "text"?, "amount"?, "ref"?, "needs_you"?}]}`; the core refuses unknown
fields, data over 256 KiB, more than 500 items, a text over 2,000 characters, control or bidi characters, empty or
repeated keys, and any `ref` other than `https://` (no credentials), `item:<id>`, `card:<id>` or `loop:<id>`. On a
project's page, a `card:<id>` must name a card waiting for the user in that project (a Home page may name any card).
A refused put writes nothing. The first put makes the page the calling bot's; later puts come from that bot or the owner.
A session that is no bot's seat, a token and the paired browser are refused. The previous data is kept as
`prev.json`. A put replaces the page's folder in one step, so a reader sees the old page or the new one whole.

The window's prompt bar on a page sends the owner's typed words to the page's bot (opening its seat when none is
open), below a fenced `Page <id> at <data hash>` reference. Only the owner sends one.

## Board

V2.5-35. The task board the window shows, written through the same core requests the window sends. Who may write
what is decided in the core on every write, never by a flag:

- Outside every session (and in the window) you are the owner: every card, no receipt needed.
- The coordinator, a session that is the parent of at least one live session, writes every card of its child
  sessions' projects, Done included. The status ends when its last child session ends.
- Any other session moves only a card it is attached to. Every other write is refused with one line naming why,
  and the refusal is kept in the card's history (the window can undo past it).
- A session's move into Done (a column with `proof = true`) needs a receipt. Without one the card stops in Review,
  the history says `receipt needed (sha, command, result)`, and the command exits 1 with
  `receipt missing · stopped in Review on the way to Done (sha, command, result needed)`.

A session's card text (title, note, group, ref, role, receipt) is plain text: control characters are refused (a note
keeps line breaks and tabs), and `list` and `self` print any stored one as `\u{..}`. Sessions on another machine reach
no board command. Every write lands in the card's history with the writer's session label (`owner` outside a session). There is no
herdr ledger import. Errors (unknown card or column, malformed receipt, a refused write) print one line, exit 1 and
write nothing.

### `nunchiro board claim <item-id> [--json]` <!-- pending: help -->

Reserve a ready, unstaffed item for 120 seconds. A second claim during that time fails, including a retry
by the same caller. The core records the caller and the claim time on the item. The lease expires automatically.
Only the owner or claimant may assign a different worker during the lease. Read-only sessions cannot claim items.

### `nunchiro board next --request <n> [--project <dir>] [--json]`
A free local builder runs this in a clean folder whose work has landed on the main branch. The core selects the first released task in roadmap order that the builder can staff under the project's current limits. A task with a worktree requires a builder in that worktree. Leads, bots, read-only sessions, Home and remote sessions cannot take work.

Start with `--request 1` and use the next number in each successful reply. The assignment, outside-content mark and retry record are saved together. Repeating the same number returns the open assignment and brief or reports its closure. While retry records exist, the ledger uses version 2 so older cores cannot discard them. It returns to version 1 when the last record is removed.

With no matching task, the command prints `no ready task` (`null` with `--json`) and exits successfully. An older core leaves tasks unchanged and the command asks for a newer Nunchiro core.

### `nunchiro board list [--json]`
One tab-separated line per task card: id, column, title, group, ref, attached sessions (`label:role`), receipt,
and a last field that is `archived` for a card in Done for longer than `done_days` (board.toml `[settings]`: 1, 7 or 30,
default 7), else empty. An archived card is only hidden in the window's Done column (it shows in the Archive fold);
nothing is deleted, and the card still counts in lane progress. `--json` prints the whole board snapshot the window
reads, with `"archived": true|false` and `done_at` (when the card arrived in Done, else null) added to each card.

### `nunchiro board create <title> [--work <kind>] [--column <column>] [--why <line>] [--group <id>] [--ref <path|url>] [--waits-on <card>]... [--attach <session> [--role <role>]]... [--json]`
Places a card, with its task fields in the same write: all or nothing (an unknown `--column`, `--waits-on` card or
attached session leaves no card). `--column` and `--why` are a second write after the card exists: a core that refuses
it (a rights refusal) leaves the card in the first column without its line, and the command exits 1. Only the
coordinator and the owner create or note cards; any other session moves only its own card. Without `--column` it lands in the first column (To do), which the Board's Next
column shows; `--column needs-you` puts a blocked-on-you item in the column whose cards raise decisions. `--why` is the
one line that says why the card waits (it becomes the card's note; a line break is refused). A session's card is
linked to that session, so it belongs to its project and that is the only project it can write to. Prints the new
card's line, or the card with `--json`. `--work` names the kind of work (see `task new`), and the task that the card
becomes keeps it. A session must name it, `other` for a question or a note. A card that exists changes its kind with
`nunchiro task work <id> <kind>`.

### `nunchiro board add <title> [...]`
The same as `create` (kept so existing scripts and prompts keep working).

### `nunchiro board note <card> <text> [--json]`
Rewrites the card's note (the line the Board shows under the title). Rights as for any edit: the owner, or the
coordinator for a card of its child sessions' projects.

### `nunchiro board move <card> <column> [--json]`
Moves a card to a column, by column id or title, or by a Board name: `next` (the first column that claims no state)
or `needs-you` (the column whose cards raise decisions).

### `nunchiro board done <card> [--receipt "<sha> · <command> · <result>"] [--json]`
Stores the receipt (three parts split on ` · `, plain text: no control characters, each part at most 4 KiB) and
moves the card into Done.

### `nunchiro board self [--json]`
The card the calling session is attached to (the latest updated one), or `no card is attached to this session`
(exit 0; `--json` prints `null`). Outside a session it is refused.

## Widgets

### `nunchiro widget new <name>`
Creates a starter script widget in `$NUNCHIRO_HOME/widgets/<name>/` (`widget.toml` and `widget.sh`). It only creates
files, so it works inside a session too; the widget starts unapproved and nothing runs until you allow it. It refuses
an existing folder, an invalid name (a-z, 0-9, `-`, `_`, up to 64) and a `widgets` folder that is a symlink. Script
widgets run only when `settings.json` has `"script_widgets": true` (off until the security review).

### `nunchiro widget allow <name> --read|--act`
Approves a widget at the read or act level, as the permission sheet does. From inside a Nunchiro session it approves
nothing, because an agent must not approve what it asks you to approve: it puts one waiting item in the window (a repeat
asks for the same item) and prints `waiting for the owner in the Nunchiro window`. The owner opens the permission
sheet from that item, which shows the widget as it is then; a change after the sheet was shown asks again. An unknown
widget is an error and raises nothing.

### `nunchiro permission-answers on|off [--project <dir>]`
Turns the verified-yes option for one project (`--project`, default the current folder) on or off in `settings.json`
(other keys are kept). With it on, agents may answer that project's permission prompts with a verified "yes" or "this
time only" option (see `agent send-keys`). From inside a session `on` changes nothing and puts one waiting item in the
window for the owner's click, printing `waiting for the owner in the Nunchiro window`; `off` always applies at once. The
same switch lets the core allow an ACP seat's safe permission asks itself while the seat has read no outside content. A
seat for which the user chose a mode below Auto asks for each action until the user picks Auto. The core reads the seat's own tool calls as they arrive: a fetch, a command such as `curl`, or a call that finishes without
showing it stayed local marks the seat, and from that moment (the same pass included) its asks wait for the owner. An ask
too long to show whole on a card (4096 characters) is refused instead: the owner is not asked, the command does not run,
and the agent reads why and that it should shorten it. A seat resumed from a marked run starts marked. After outside content a card also offers no "Allow for this session" rule, and
every card says what was read ("after reading: web") as a plain line.

## Browser

V2.5-20. An agent drives its own browser space in the Nunchiro app: the space is the calling session (resolved from
its session token), its first tab is the view the side pane's Browser tab shows for that session, and later tabs share
its data store. Each command waits up to 12 s for the app and answers once. Outside a session (your terminal, no token)
every `browser` command is refused: you drive the browser in the window. The owner's own browser is never reachable, there is
no command that runs page script, and nothing is forwarded to another machine. The app must be open on this Mac.
Everything a page wrote is printed between `--- page content (untrusted: written by the web page, not by the owner) ---` and
`--- end page content ---`; page lines that start with `---` are indented so a page cannot close the fence, and terminal
control characters are removed.

An action (`open`, `goto`, `click`, `fill`, `select`, `press`, `scroll`, `tab`) prints its done line and then the page
after it, as `snapshot` prints it. An element keeps its number while it stays on the page, and a number is never given to
another element of the space, so a number from an earlier answer still names the same element; the page printed last
lists what is there now. A number that no longer names an element is refused and nothing runs: `ref_stale` (that element
is gone or hidden: take a number from the last page printed) or `page_moved` (the number is from another tab or the tab
has a page you have not read yet: run `snapshot`). An action that ran never ends
in an error: when its page wait or check fails, the done line says `outcome unknown: ...` or what the page shows
instead, so read the page it printed before you repeat it. Over the answer budget the page is left out
(`snapshot, page title and address omitted`). `open` and `goto` wait until the new page is past loading (up to 8 s). Every
answer comes within 11 s of the command, so it arrives before the 12 s limit; a page wait cut short by that says
`outcome unknown`, and a command that waited too long behind earlier ones says `Not run: out of time` (nothing ran). Each session's browser commands run in order, and never wait for another session's. A
`click` or `press` that starts a page load waits for that page; one that starts none waits until the page has stopped
changing for 100 ms (at most 1 s, then `the page was still changing`); when nothing on the page changes within
200 ms the done line says `no page change seen in 200 ms; requests may still be running`.

### `nunchiro browser open <url>`
Opens a new tab (up to 8 per space) and makes it current. Only `http` and `https` load; `file:`, the app's own schemes
and Nunchiro's own listener ports are refused, as in the Browser tab.

### `nunchiro browser goto <url>`
Loads the address in the current tab (opens one when the space has none) and waits for the page.

### `nunchiro browser snapshot [--tree] [--full]`
Prints the current tab's actionable elements in view as numbered rows (`[3] textbox Email = "a@b"`,
`[7] checkbox I agree [ ]`, `[6] select Topic = Choose (Billing | Bug)`), then up to 6,000 characters of visible text,
and `more below` / `more above` hints. An element keeps its number across snapshots and actions on the same page; new
elements and new pages get new numbers. Password, file and hidden inputs are never
listed: a login is a `handoff`. `--tree` prints a role outline with the same numbers as `[ref=N]`; `--full` covers the
whole page instead of the viewport (up to 60,000 characters of text, 1,000 rows). A page picks its own strings, so they
are capped: title 200 characters, address 1,000, field value 200, a select's first 5 other options and `… N more`. Over
the row or answer budget the first 80% and the last 20% of rows are listed and `N more elements in the middle not listed`
counts the rest. In `--tree` every quoted string is one line with its quotes escaped.

### `nunchiro browser screenshot [--full] [--out FILE]`
Saves a PNG of the current tab as drawn (the viewport; `--full` the whole page, cut at 8,000 px tall, and then says so)
and prints the tab line inside the fence and, after it, `screenshot: <path> (W x H px, N bytes)`. The app writes the
image to `<home>/browser-shots/<session>.png` (each screenshot replaces the session's last one, and the file is deleted
when the session closes); `--out FILE` copies it to `FILE` and prints that path. A picture over 16 million pixels (a
tall page on a Retina screen) is drawn narrower to fit, and an image over 20 MB is refused. A reading verb: it changes nothing on the page, though
`--full` lays the page out at its full height for the moment of the picture.

### `nunchiro browser click <n> [--note TEXT]`
Clicks element `n` with a native mouse click at its centre (pages see a trusted event), after scrolling it into view.
Refused when another element covers that point, and with `ref_stale` or `page_moved` as above.

Before it clicks, the app reads the control from the live page. A control that commits (its words send, post, publish,
delete, remove, cancel, confirm, order, book, transfer and the like, or the submit of a form with payment fields) is not
pressed: the app pictures it and the core raises a Step card for the owner with the control's words, up to 20 of the
form's plain fields (never a password or payment field), the page address and the picture. `--note` is one line from
the agent, shown on the card apart from that evidence and never as it. The verb prints `OWNER_ASKED: ...` at once: end
the turn. The owner's answer comes back as a line in the session; after a yes, run the same command again within ten
minutes: it runs once, and only while the page is unchanged (else `step_stale`, and nothing is pressed). A card nobody
answers counts as No after 30 minutes.

A control that can pay (pay, buy, order, purchase, subscribe, checkout, transfer or book words, an amount of money, or any
commit on a page with payment fields or a wallet button) is never pressed and has no yes: the owner gets the page
(`USER_IN_CONTROL: ...`) and pays by hand.

### `nunchiro browser fill <n> <text>`
Gives text field `n` the keyboard focus, clicks it, selects its content and types `<text>` through the view's text
input (trusted `input` events); the rest of the line is the text. The text only ever goes into field `n`: when the field
will not take the focus the verb is refused with `focus_refused` and nothing is typed. Refused for anything that is not a
text field, and with `ref_stale` or `page_moved` as above.

### `nunchiro browser select <n> <option>`
Chooses an option of select `n` by its label or value (a DOM change, not native input).

### `nunchiro browser press <key> [--note TEXT]`
Sends one native key: Enter, Tab, Escape, Backspace, Space, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, PageUp,
PageDown, Home or End. Enter in a form, or Space on a focused button, is read as that form's submit control first and
asks the owner as `click` does.

### `nunchiro browser lease <host> [--note TEXT]`
Asks the owner, on a Lease card, to let this session act (click, fill, select, press, or go to an address with a
query) on `host`, that exact host and not its subdomains, for up to 30 minutes and at most 20 actions that ran. Only in
a space bound to a named profile, and only for one of its allowed hosts: there every acting verb needs a lease on the
page's host (`lease_needed:` without one); elsewhere the ask is refused with `lease_not_needed`. A lease never covers a
commit or a payment: those still ask on their own, and use none of its actions. It ends when the owner takes control
of the page, when the session closes, after 30 minutes or 20 actions, or when the core restarts. Prints
`OWNER_ASKED: ...`: end the turn and wait for the owner's answer line.

### `nunchiro browser scroll <up|down>`
Scrolls the current tab by most of a screen.

### `nunchiro browser tabs`
Lists the space's tabs with their titles and addresses; `*` marks the current one.

### `nunchiro browser tab <n>`
Makes tab `n` current.

### `nunchiro browser handoff <reason>`
Tells the window that the agent needs the owner (a password, a captcha, a payment) and prints `USER_IN_CONTROL: ...`: the
agent stops browser work until the owner says to go on. The window's chip and Hand back control are a later package (WP3).

## Layout

### `nunchiro layout ...`

Changes the window layout (`$NUNCHIRO_HOME/layout.toml`, default `~/.nunchiro/layout.toml`) with the same actions as the
GUI's layout edit (the GUI has no `:` command line since needs 153; this CLI stays for agents and scripts). The words go to an open Nunchiro window, which applies them and saves the file,
so the CLI and the GUI write the same `layout.toml`. With several windows open, the command goes to the one the
user last worked in (clicked or typed in), else the most recently opened. It works from inside a session too.

```
nunchiro layout split <up|down|left|right> <widget> [--pin SESSION] [--zone ZONE] [--size PX]
nunchiro layout stack <widget> [--pin SESSION] [--zone ZONE]
nunchiro layout edge <up|down|left|right> <widget> [--pin SESSION]
nunchiro layout add <widget> [--pin SESSION]
nunchiro layout move <zone> split <dir>|stack|edge <dir> [--zone ZONE] [--tab N]
nunchiro layout remove <widget> | remove --zone ZONE [--tab N]
nunchiro layout pin <session> [--zone ZONE] [--tab N]
nunchiro layout unpin [--zone ZONE] [--tab N]
nunchiro layout resize <zone> <px>
nunchiro layout reset | undo
```

- Widgets (v1a): `tree`, `needs_you` (the Needs you tray; legacy `waiting` is accepted as an alias), `terminal`, `composer`; v1b adds `diff` and `files` (the
  focused session's folder, read only). A widget may appear more
  than once; an unpinned one follows the focused session, `--pin SESSION` (an id or the session's shown name)
  keeps it on one session.
- Zones are named in the file (`id`); the default layout has `terminal` and `composer` zones and no Needs you tray
  (the Decisions panel lists every ask), and new zones are named after their widget (`terminal-2`, `needs-you`).
  Without `--zone` a command acts on the first terminal zone.
- `split` halves the zone (both halves share the space) and is refused when either half would go below its
  widget's minimum size. `edge` adds a zone at a window edge (264 px wide or 160 px high). `add needs_you` places a
  Needs you tray zone directly above the composer.
- `remove needs_you` removes the Needs you tray.
- `reset` restores the default layout. `undo` steps back the file itself, up to 3 earlier versions written by
  Nunchiro (a window or the CLI), and needs no window. A hand edit, or any change
  Nunchiro did not write, ends that history: `undo` then says there is nothing to undo instead of dropping the
  edit.
- Output is JSON like the other commands: `{"type":"text","text":"<the command it ran>"}`.
- Errors: no running core or no open window (edit `layout.toml` by hand instead; `undo` needs no window); the
  target window is in layout edit mode (press Done or Cancel there first); an unknown widget, zone or option; a
  `layout.toml` that does not parse, which is kept untouched until it is fixed or removed.

#### `layout.toml`

Written by the window, editable by hand; the window reloads it on change. A file that does not parse, or has a
newer `version`, is never overwritten: the window keeps its last good layout and names the bad line in the
status bar. Without a file the default layout applies, and nothing is written until the first change.

```toml
version = 1

[root]
id = "main"
split = "row"            # "row": side by side; "column": top to bottom

[[root.children]]
id = "left"
size = 256               # pixels along the parent split; absent: share the rest
split = "column"

[[root.children.children]]
id = "tree"
widgets = ["tree"]

[[root.children.children]]
id = "inspector"
size = 190
widgets = ["inspector", "terminal@v1a-03"]  # two tabs; the second is pinned to session v1a-03
active = 1                                  # the tab shown first (0-based)
```

## Window-only APIs

The window's local API has operations with no CLI command: files (list, read, search), chat history,
approvals status, the board, and the quit settings. Every request, answer and event is in the published schema
([api.md](api.md)); the window's own operations are marked `x-stability: window` there and may change.

### `nunchiro api schema`
Prints the local API as one JSON Schema (draft 2020-12), the file `docs/api/nunchiro-api.schema.json`: the envelope
a caller writes to `core.sock`, the response it reads back, and the lines of `nunchiro events`. Each request
variant carries `x-stability`: `stable` for what an outside token may call, `window` for the rest. Needs no core.
See [api.md](api.md) for the socket, the callers and an example client.

## Plugins

A plugin is one folder, `$NUNCHIRO_HOME/plugins/<id>/`, that adds panels, commands and settings; see
[plugins.md](plugins.md), the guide to writing one. It is off and not approved after it is made or copied in, and runs nothing until both
change. `new` and `check` touch only the folder, so they work inside an agent session; the others are the owner's.

### `nunchiro plugin new <id> [--with panel,command,setting,gate]`
Writes a starter plugin (all four parts by default; `gate` is a check that allows every start) that passes `plugin check`. Never replaces a file.

### `nunchiro plugin check <id>`
Checks `plugin.toml` by the core's rules, then runs each script panel, command and check once in the widget sandbox on a
sample input, before and without any approval. Prints `ok` or `failed` per part; exit 1 when any part failed.

### `nunchiro plugin list [--json]`
One row per plugin: id, on or off, and approved, not approved, changed since approval, or broken (with why); also
which setting stops it (`script_widgets` or `web_widgets`).

### `nunchiro plugin on <id>`
Turns the plugin on. Its parts still run only while its approval matches its files.

### `nunchiro plugin off <id>`
Turns the plugin off; its panels leave the Widget library and its commands stop.

### `nunchiro plugin allow <id>`
Approves the plugin's files as they are now (the same as Review in the window). From inside an agent session it
asks the owner instead: one waiting item in the window.

### `nunchiro plugin run <id> <command>`
Runs one of the plugin's commands now, with no project, and prints its output.

### `nunchiro plugin remove <id>`
Moves the folder to `$NUNCHIRO_HOME/plugins/.removed/<id>-<time>` and forgets its switch and settings; move it back
to undo.

### `nunchiro plugin catalog [--json]`
Lists the plugin catalogue (`plugins/catalog.json` of the Nunchiro repository, read from GitHub): id, version, name
and what it does.

### `nunchiro plugin install <id>`
Downloads the catalogue's plugin at its pinned commit, checks every file's SHA-256 and writes the folder only when
all match (an older version moves to `plugins/.removed/`). It is off and not approved: run `plugin allow` and
`plugin on` after reading what it asks for.
## Triggers

A trigger starts an agent run when something outside calls it; see [triggers.md](triggers.md). Only the owner adds,
pauses and removes one; the owner or a token of the `trigger` scope fires one.

### `nunchiro trigger add <name> --on cli|webhook|github [--provider github|slack|linear|plain] --kind claude|codex --project <dir> --task <text> [--repo <owner/name> --event checks_failed|changes_requested|labeled|mentioned] [--issue-label <l>] [--any-author] [--label <name>] [--model <m>] [--effort <e>] [--auto]`
Owner only. Adds a trigger that starts this run. `--on webhook` reads the shared secret from stdin (one line, at
least 16 characters); `--provider` pins whose signature its address takes (GitHub's, Slack's, Linear's or the plain
`X-Nunchiro-Secret`) and refuses every other provider's header. `--on github` reads `--repo` with your `gh` for `--event` (`labeled` takes `--issue-label`); pull request events
watch your own pull requests unless `--any-author`. A `mentioned` trigger always asks first.
Without `--auto` a fire leaves a card in Decisions and starts on Start.

### `nunchiro trigger propose <name> --on cli|github [--repo <owner/name> --event checks_failed|changes_requested|labeled] [--issue-label <l>] [--any-author] [--kind claude|codex] --task <text>`
A project's lead, from its session: asks the user on a card for a trigger in its project. Nothing is stored until
the user's yes, which adds it asking first. A webhook trigger is not proposed: its secret and provider are the
user's.

### `nunchiro trigger provider <name> github|slack|linear|plain`
Owner only. Pins a webhook trigger made without `--provider` to one provider; then its address takes only that
provider's signature.

### `nunchiro trigger list [--json]`
Owner only. Name, how it is fired, ask or auto, on or off, project, and the last fire (its session or why not).
A webhook trigger with no provider ends its line with "provider not set" and the command that sets it.

### `nunchiro trigger fire <name> [--data @<file>|-]`
Fires a `cli` trigger; the data reaches the session after the task as quoted data (4 KB at most). The owner, or a
token made with `--scope trigger`.

### `nunchiro trigger pause <name>`
Owner only. The trigger stays listed and fires nothing; a webhook trigger's address closes when none is on.

### `nunchiro trigger resume <name>`
Owner only. Turns it on again.

### `nunchiro trigger remove <name>`
Owner only.

## Other machines

Each Mac runs its own core; see [remote.md](remote.md) for install, SSH settings and project mappings.

### `nunchiro --machine <alias> <command>`
A global flag that must come first. It runs `<command>` against the core on the machine named by the SSH alias
(`~/.ssh/config`, host key already verified; Nunchiro never prompts or edits SSH). Every command in this reference
works the same way, for example `nunchiro --machine macbook agent prompt worker 'Reply with OK.' --wait --until done`.
Each request has a 6 second bound; after a timeout the remote action may still have happened, so check
`machine status` or read the worker before repeating a state-changing command. `serve` and `serve restart` with
`--machine` start or restart the remote core. Both machines must run exactly the same Nunchiro version.

From a session, `--machine` still reaches only workers that session started remotely (unchanged by the local rule
above): `session start` or
`agent start` with `--project` set to the owner-mapped remote path (an unmapped project is refused), then prompt, send,
read, wait on and close those workers. Startup dialogs stay deny/Esc-only and the slash-command rule holds on the remote core. A session never gets
a remote owner token, so other operations on the remote core (`serve`, `serve restart`, `widget allow`, other sessions)
are not available to it.

### `nunchiro machine list [--json]`
Reads This Mac and all configured or remembered paired environments from cached core state without spawning SSH. Shows
status, active worker count, worker cap and role note. Both the owner and local sessions may call it; for session
callers, each paired environment's project folder mappings are filtered to the caller's own project.

### `nunchiro machine meta (--this-mac | <alias>) [--role <text>|--clear-role] [--max-workers <n>|--clear-max-workers]`
Owner-only command that updates role notes (at most 80 characters, no control characters) and worker caps (`1..=64` or
unlimited) in `$NUNCHIRO_HOME/machine-meta.v1.json`. Keeps `settings.json` unchanged for downgrade compatibility.

### `nunchiro machine status [<label>]`
Reports `reachable`, `unreachable` or `version_mismatch` (with an error) for the named alias, or for every configured and
remembered alias when no label is given.

### `nunchiro machine storage [--json]`
Shows what uses the disk in Nunchiro's data folder on this Mac: by kind (sessions of each agent, files of sessions,
providers, chat events, Board and tasks, backups, logs, worktrees, other), by time since the last change, and by the
state of the session (running, ended, closed, or its record is gone). It reads names, sizes and times only, opens no
file, follows no link and deletes nothing: closed sessions are resumed from these folders. The look ends after 10 seconds
or 2,000,000 entries; the answer then says "Not complete", and a size with `+` is larger than shown. Files that share
their space on the disk count in full each. The folder that Claude keeps outside the data folder is not measured. Only
you can ask: a session, a token, a paired browser and a linked Mac are refused. The answer holds no file or session names.

### `nunchiro machines [--json]`
Lists This Mac and every linked machine (writable and `read-only`), showing status, access level, worker count, role note,
and writable fleet totals (`read-only` machines are excluded from writable totals).

### `nunchiro machines show <m> [--json]`
Shows the snapshot, policy, condition rules, links and folder notes for `this` (This Mac) or `<m>`.

### `nunchiro machines set <m> [--max-workers N|auto] [--heavy N|auto] [--placement prefer|normal|avoid|off] [--pacing auto|off] [--disk-low-gb N|auto] [--label +x|-x] [--role-note <text>] [--fleet-runs-on this|any]`
Owner-only command that updates `$NUNCHIRO_HOME/machine-meta.v2.json` and refreshes the `machine-meta.v1.json` downgrade
shadow. Use `this` for This Mac. Sessions are refused.

### `nunchiro machines when <m> add|remove|reset`
Owner-only command that edits narrowing condition rules (`on_battery`, `low_power`, `disk_low`, `memory_tight`, `busy`)
for `this` or `<m>`. Rules only narrow and never widen. `reset` restores the two built-in defaults (`on_battery -> avoid`
and `disk_low -> avoid`).

### `nunchiro machines link <to> [--from <m>] [--access read-only|manual|accept-edits|auto|full-access]`
Owner-only command that creates or updates a directed link (default `manual`). `read-only` links are stored only in
`machine-meta.v2.json` (absent from `machines.json` and `settings.json`) and refuse every non-read request with
`read_only_link`. Links whose origin is another machine are read-only here. CLI linking never auto-maps folders.

### `nunchiro machines unlink <to> [--from <m>]`
Owner-only command that removes a link from this Mac, invalidates its durable routes, and leaves any running sessions on
the remote machine untouched.

### `nunchiro machines propose <m> [--max-workers N|auto] [--heavy N|auto] [--placement ...] [--pacing ...] [--label +x|-x] [--role-note <text>] --reason <text>`
Session-only command that raises one `Needs you` approval card for the owner and writes nothing until approved.

### `nunchiro place explain --project <dir> [--machine <m>|auto|local] [--needs <x,y>] [--mode manual|accept-edits|auto|full-access] [--class <class>] [--continues <id>] [--json]`
Read-only dry run of `place()` for the owner or a local session caller. Starts nothing; prints the chosen machine and rule (or typed refusal) together with every machine candidate and its closed reason codes.

### `nunchiro projects folders [<project>] [--find] [--set <m>=<path>] [--remove <m>] [--json]`
Lists mapped project folders on linked machines (unmapped folders show as `unchecked` without `--find`). With `--find`, runs read-only, bounded remote discovery (`FolderProbe`,
5 s and 2,000-directory limit, no shell commands, never clones or writes) by normalized `origin` URL. Matches are shown
as `Found` (or `truncated` if the search hit its bound before matching) and are never mapped automatically without explicit owner confirmation.
`--set <m>=<path>` (owner-only) manually maps a folder and clears any `excluded` tombstone; `--remove <m>` (owner-only) removes the mapping and writes an `excluded` tombstone so discovery never re-adds it.

### `nunchiro projects runs-on <project> default|this|any|<m>`
Owner-only command that sets where a project's workers run (`default`, `this`, `any`, or a writable linked machine that has a mapped folder for the project).

### `nunchiro tree list [--json]`
Owner only. Lists the projects currently filed in the sidebar tree (`added`, `groups`, `pins`, `names`) along with each folder's state reported by the running core (`ok`, `missing`, `offline`, `no_access` in `--json`; `[ok]`, `[missing]`, `[offline]`, `[no access]` in plain text).

### `nunchiro tree remove <PATH> [--close-sessions]`
Owner only. Removes `<PATH>` from the sidebar tree through the running core RPC (unpinning, ungrouping, un-adding, and clearing any custom name). Paths that no longer exist on disk still match their stored string (with trailing slashes and lexical `.`/`..` normalized). Matching the window's Remove dialog, refuses when the project has listed git worktrees, sessions running in another folder outside the project directory and its listed worktrees, or running sessions; when only non-running sessions in the project directory exist, refuses unless `--close-sessions` is passed, in which case those sessions are closed first.

### `nunchiro tree prune [--close-sessions] [--dry-run]`
Owner only. Queries folder states from the running core and removes only projects whose folder state is `missing` (never pruning `offline` unmounted volumes or `no_access` folders). Before acting on each project, re-reads sessions and listed worktrees; skips and reports projects with listed worktrees, sessions in another folder outside the project directory and listed worktrees, running sessions, or non-running sessions without `--close-sessions`. Continues past individual removal errors, prints the full removed/skipped/failed summary, and exits non-zero if any removal failed. `--dry-run` reports what would be removed without mutating anything.

### `nunchiro --version`
Prints `nunchiro <version>`.

### `nunchiro hold <session-id>`
Internal (V2-1a): one session's PTY holder. Only the core starts it, with the listening socket
`$NUNCHIRO_HOME/holders/<short id>.sock` (0600) as its stdin; run by hand it exits with "nunchiro hold is started by
the core". It owns the agent's PTY, process group and 1 MiB replay, admits only a peer outside every session, and in
this version ends (stopping its agent) when its core's connection closes.

## Extensions

Ticket 455. The skills, hooks and MCP servers of Settings from a terminal. Each command is sent to the core as the owner's, so
inside an agent session the core refuses it as it refuses the window's. A change applies to new sessions.

### `nunchiro extensions list [--json]`
One line per item: id, kind (`skill`, `hook` or `plugin`), on or off, and its one-line description; `--json` prints the
rows as JSON. The last two rows are the window's two Nunchiro switches (ticket 580): `nunchiro-hooks` (the hooks
Nunchiro adds to new sessions) and `orchestration` (the orchestration skill). A folder with only skills is a `skill`,
only hooks a `hook`, both a `plugin`.

### `nunchiro extensions show <id> [<path>]`
The item's kind, state, description, its folder (custom items: edit the files there with your own editor, or in the
window; a change applies to new sessions), skills, the commands its hooks run, and its files with their sizes. With a
path, prints that file of the item; control characters other than line ends and tabs are shown as a mark.
`show nunchiro-hooks` lists the hooks Nunchiro adds, one line per event (read only); `show orchestration` says what
the skill is. Neither has files, so a path is refused.

### `nunchiro extensions new <name> --about "<one line>" [--hook]`
Creates a custom item under `$NUNCHIRO_HOME/extensions/`: one starting skill file (`skills/<name>/SKILL.md`), or with
`--hook` one starting `hooks/hooks.json` with a command that only prints a line on the Stop event. It starts off; turn it
on with `nunchiro extensions on custom:<name>`. The message names the file to edit.

### `nunchiro extensions on <id> [--yes]`
Turns the item on. An item that can run commands (a hook item, an item with hooks, and every custom item) first
lists the commands its hooks.json runs, at most 200 (a custom item without one says to read its files). The line under
the list says that all of them are shown, or in exact numbers what is not: commands past the 200, commands cut at 300
characters, hooks of another kind. Then it asks `Turn it on? [y/N]`; `--yes` answers yes after you have read them. A no, or no terminal to ask in, changes nothing
and exits 1. Ticket 456: the window asks the same way (Settings shows the commands and needs Turn on),
and the core refuses an `extensions.enabled` change that adds such an item unless the request names it in
`extensions_confirmed`.

For `nunchiro-hooks` and `orchestration` no question is asked: they change what Nunchiro adds to new sessions, and
the hooks only report events to Nunchiro.

### `nunchiro extensions off <id>`
Turns the item off. For `nunchiro-hooks` it is the window's "Add Nunchiro hooks to new sessions" switch.

### `nunchiro extensions mcp [add <name> [--project <dir> | --home-only] -- <command> [<arg>...] | remove <name>]`
Nunchiro's own MCP servers, the ones Settings shows as added for Nunchiro sessions. Each server goes to new Claude and
Codex sessions on their launch line; the agents' own config is never written. Without a word, lists one line per
server: name, `all projects`, `Home only`, or the project folder it is for, its command, and a mark when the entry was changed
outside Nunchiro (no session gets it until it is removed or added again).

`add` stores the command (no env: a server that needs env gets it from your shell). With `--project`, only sessions of
that project folder get the server, a worktree's sessions included; a relative folder is taken from where you run the
command. With `--home-only`, the server is mounted only in locked Claude Home seats (never in project seats, worktrees,
or Codex), and each tool call asks for confirmation in the Home seat lock hook (and is refused when account connectors
are turned off). `--home-only` cannot be combined with `--project`. Added again under the same name for the same scope,
the server is replaced. A name already added for one scope cannot be added for another (`all projects`, `Home only`, or
a project folder): the command says so in
one line, and you remove the old one first or pick another name. `remove` takes it out of new sessions. Each change
prints the list.

The file is `$NUNCHIRO_HOME/extensions/mcp.json`; each entry carries a seal over its name, command and scope, so an
entry edited by hand (its project or `home_only` flag too) is not started. An entry for all projects is written as before,
so an older Nunchiro reads and starts it; an older Nunchiro starts no one-project or `home_only` entry.

## Skill

`plugin/skills/nunchiro/SKILL.md` teaches an agent this CLI. The core writes the plugin into
`$NUNCHIRO_HOME/plugin/` and starts every Claude session with `--plugin-dir` pointing there; nothing is written under
`~/.claude`. For Codex, copy the file by hand into the skills folder of your own Codex setup.

## Skills

### `nunchiro skill get nunchiro [--file <name>] [--full]`
Prints a reference file of the `nunchiro` skill compiled into this binary: `dialogs.md` by default, one file with
`--file` (`dialogs.md`, `workers.md`, `widgets.md`, `browser.md`, `hands.md`,
`run.md`; any other name is refused), or every file with
`--full`. The skill every Claude session loads stays short (what Nunchiro adds to each agent's context is kept under
4 KB) and names these files for an agent to read when its task needs one. Built in only: no file in the user's folder
replaces one, since an agent follows them as the skill's own text. Needs no core.

### `nunchiro skill get team [--file <name>] [--full]`
Prints the rules a teammate's short brief sends it to: `member.md` (every teammate: memory, room, rules) by default,
`lead.md` (a place's lead), `home.md` (the Home lead, with the mail and calendar duties), or every file with `--full`.
Built in only: no file in the user's folder replaces one, since they are part of the brief. Needs no core.
A locked Home seat reads it (no flag, or `--file` with one of the three names) and `skill get nunchiro --file run.md`
without asking, in every mode.

### `nunchiro skill get orchestration [--file <name>] [--full]`
Prints the orchestration guide compiled into this binary: `guide.md` by default, one file with `--file`
(`guide.md`, `review.md`; any other name is refused), or every file with `--full`, each after a
`<!-- file: <name> -->` line. A file of the same name in `$NUNCHIRO_HOME/skills/orchestration/` (default
`~/.nunchiro/skills/orchestration/`) replaces the built-in one; a link there or a file over 256 KiB is refused, never
followed or cut. Updates never write that folder. Needs no core.

### `nunchiro skill get classic [--file <name>] [--full]`
Prints the optional legacy classic orchestration templates compiled into this binary: `levels.md` by default, or
`brief-template.md` and `report-template.md` via `--file` or `--full`. A file of the same name in
`$NUNCHIRO_HOME/skills/classic/` replaces the built-in one under the same size and symlink checks. Needs no core.

### `nunchiro skill propose <name> --file <SKILL.md> [--item <id>]`
Proposes a new or updated managed skill at `$NUNCHIRO_HOME/skills/<name>/SKILL.md`. Validates the skill slug,
YAML frontmatter (`name` and `description` only; refuses `hooks`, `allowed-tools`, `mcp`, `tools`, hidden/bidi
characters, control characters, and command substitution), secret-free content, at most 60 changed lines against
the current `SKILL.md`, and total always-loaded skill metadata strictly under 4,000 bytes. Writes nothing to the
live skill before approval: stages the proposed bytes and raises a Skill Diff card in Decisions for the owner's yes.
Applying uses compare-and-swap on the live file's SHA-256 hash and saves a 30-day rollback backup before replacing
the live skill.

### `nunchiro skill get <name> [--file <path>] [--project <dir>] [--json]`
Resolves a skill by name in one unified order across both plain text and `--json`: built-ins (`orchestration`, `classic`, `nunchiro`, `team`) > the current seat's bot skills > managed skills (`$NUNCHIRO_HOME/skills/<name>/SKILL.md`) > read-through multi-file Skill Library bundles (precedence: project-local `.claude/skills`, `.agents/skills`, `.codex/skills` > `$NUNCHIRO_HOME/library/skills` > `~/.agents/skills` > `~/.claude/skills` > `~/.codex/skills` > `~/.gemini/*/skills` and `~/.gemini/skills`). When `--project` is omitted, project-local roots default to the current working directory; symlinked project roots that resolve outside the project folder are ignored. For library bundles, prints `SKILL.md` together with its bundle directory path and sibling files (`references/`, `scripts/`, `templates/`); pass `--file <relpath>` to read one sibling file inside the bundle (path traversal, control characters, and symlinks escaping the bundle are refused; `--file` on non-bundle bot or managed skills returns an error rather than falling through). Pass `--json` for structured metadata and content (`source` is `"built-in"`, `"bot"`, `"managed"`, or the library root origin). Needs no core.

### `nunchiro skill get <name> --role [--file <path>]`
Prints a skill of the role that the calling session has a seat in, or one of its files, from the core's kept copy: the
text the user chose when the seat was taken, also when its source or the role changed since. Any other name is refused,
and so is a copy that was changed. Without `--role` the lookup above is used, so a project's skill and a role's skill of
the same name never replace each other. Needs a running core.

### `nunchiro skill list [--project <dir>] [--json]`
Lists all resolved skills in the same unified order across plain text and `--json` (deduplicated by highest-precedence source): built-in skills (`orchestration`, `classic`, `nunchiro`, `team`), the current seat's bot skills, active managed skills under `$NUNCHIRO_HOME/skills/<name>/SKILL.md` with their 8-character content hash, and read-through Skill Library bundles (including `~/.gemini/skills` and `~/.gemini/*/skills`) with their source origin, bundle file count, and description. When `--project` is omitted, project-local roots default to the current working directory. Pass `--json` for machine-readable output with a `source` field on every entry. Needs no core.

### `nunchiro skill find <query> [--project <dir>] [--limit <n>] [--json]`
Searches discovered Skill Library bundles (including `~/.gemini/skills` and `~/.gemini/*/skills`) by name, description, and YAML frontmatter tags (case-insensitive multi-term match, deterministic relevance ranking). Defaults to 20 results and uses the current working directory when `--project` is omitted; pass `--limit <n>` to cap results, `--project <dir>` to override the project folder, or `--json` for structured output. Needs no core.

### `nunchiro skill undo <name>`
Restores the latest saved backup of `$NUNCHIRO_HOME/skills/<name>/SKILL.md` (or removes a newly created skill whose
prior state was absent) after verifying no secrets are present. Owner-only: refused to sessions, outside tokens,
remote forwarding, and paired browsers.

While Settings > Orchestration is on (default), Claude sessions get the `orchestration` stub in the `--plugin-dir`
plugin and Codex sessions get one `-c developer_instructions=...` line pointing at this command; nothing is written
under `~/.claude` or `~/.codex`. Off: new sessions get neither. Nunchiro sets no worker or depth limits; each agent
follows its own settings. Only the owner changes this switch.

## Life Bridges (Nunchiro Hands)

Layer 1 bridges run inside the separate, LaunchServices-launched `Nunchiro Hands.app` helper so macOS privacy grants
stay isolated from `Nunchiro.app` and agent shells. Free reads require `private` Reach for session callers; writes stage
Exact cards through the Outbox and Effect State Machine.

### `nunchiro life status [--json]`
Reports whether `Nunchiro Hands.app` is attached, its version and granted capabilities, and whether the main app or core
unexpectedly holds any macOS TCC grant (Accessibility, Automation, Calendar, or Reminders).

### `nunchiro life calendar list|get|create|move [--from <ISO>] [--to <ISO>] [--calendar <name>] [--json]`
Reads calendar events (`list`, `get`) via EventKit inside `Nunchiro Hands.app`, or stages an Exact Outbox card for
creating (`create`) or moving (`move`) an event.

### `nunchiro life reminders list|add|complete [--list <name>] [--include-completed] [--json]`
Lists reminders (`list`) via EventKit inside `Nunchiro Hands.app`, or stages an Exact Outbox card for adding (`add`) or
completing (`complete`) a reminder.

### `nunchiro life notes search|read <query-or-id> [--limit <n>] [--json]`
Read-only search (`search`) and read (`read`) of Apple Notes via compiled in-process Apple Events inside
`Nunchiro Hands.app`. Notes has no native write operation; writes go through a hash-pinned Shortcut card.

### `nunchiro life shortcut list|allow|revoke|allowlist|run [--sha256 <hex>] [--input <text>] [--json]`
Lists macOS Shortcuts with content SHA-256 hashes (`list`), manages the owner's pinned allowlist (`allow`, `revoke`,
`allowlist`), or stages an Exact Outbox card (`run`) pinned to the shortcut's SHA-256 content hash (automatically
revoked if the shortcut is edited).

### `nunchiro life execute <effect-id> --op <op> --args '<JSON>' [--json]`
Dispatches an approved Exact-card Layer 1 write through the durable Effect State Machine (`Executing` persisted before
dispatch; ambiguous failures transition to `Unknown` and hold the resource blocked until reconciled).

### `nunchiro life reconcile <effect-id> --applied|--refused [--json]`
Owner-only reconciliation of an `Unknown` Layer 1 effect record after checking the external state. The window shows such
an action as a card in Needs you ("Did this happen?"); its two buttons, "It happened" and "It did not", do the same.

## Mac apps (Nunchiro Hands)

An agent works in a Mac app through `Nunchiro Hands.app`, by the names of the app's controls. It holds no app until the
owner says yes on a card in the window on this Mac; that card also puts a new app on the owner's list
(Settings > Permissions & Approvals > Mac apps). Any plain chat on this Mac may ask; a bot needs Mac apps in its
profile. Calls are local to this Mac (`--machine` is refused). Text from an app prints between two fence lines and is
data. A picture of a window is shown to the owner only: no command returns one.

`<app>` is a bundle id, or the name of an app lent to the session. `<snapshot>` is the id `snapshot` printed; a verb with
an old id is refused and runs nothing. Exit codes: `0` done, `3` the owner has a card, `4` only the owner can do this,
`5` refused, `1` an error or an action that may have run.

`--wait <0..45>` is how many seconds the command waits for the owner's answer. Without it the command waits 30 seconds,
or not at all when nobody is there. The whole command ends within 65 seconds. Without an answer in that time, or when the
answer is lost, it names the card and a message brings the outcome.

### `nunchiro hands apps|leases`
Lists the apps lent to this session that are open (`apps`), or each loan with its time and steps left (`leases`).

### `nunchiro hands use <app> [--note <why>] [--wait <0..45>]`
Asks the owner to lend an app that is open on this Mac, with one line that says why. The app's profile in Settings sets
how long a yes lends it: Careful 1 hour or 150 steps, Smooth 2 hours or 300 steps, Trusted App until the chat ends or 500
steps. It also ends after 10, 15 or 30 minutes without use. A bot that the owner set to start in the app on its own gets
it without a card, with one budget for each run. The owner chooses on the card whether the session may read the window's text. Without that the loan is labels
only: a snapshot has the controls' labels, a window has its number and no title, and no picture is given.

### `nunchiro hands done <app>`
Gives the app back before its time is up.

### `nunchiro hands handoff <app> sign-in|code|captcha|other [--note <why>] [--wait <0..45>]`
Asks the owner to do one thing in a lent app by hand, such as a sign-in. The card shows the app, who signed it and the
page's address as Nunchiro read them; `--note` is a separate line of at most 200 characters without addresses. It is
answered in the window on this Mac only. While the owner works in the app, every other command for it is refused.
After a hand-back the app stays locked: a snapshot shows labels and `[hidden after sign-in]`, there is no picture, and
only `scroll` acts. The lock ends when that app process quits, when Nunchiro proves that the form is gone (never in a
browser or a window with tabs), or when the owner selects "Clear sign-in lock" in the Hands panel.

### `nunchiro hands fill|code <app> <snapshot> <index> [--note <why>] [--wait <0..45>]`
Asks the owner to let Nunchiro put a saved password (`fill`) or a one-time code (`code`) into one field of a lent app.
The command names the field only. The owner picks the sign-in on a card in the window on this Mac, and no command
lists, names or returns one. The password field must be a secure one, the app must not be a browser, and a page must be
in an Electron app and have one `https` address for the form and for the page around it. Anywhere else the answer says
to use `handoff`. One yes for a password also covers the code of the same sign-in after it, for two minutes from the
owner's click; a stop, a takeover, a new message, another address or the next yes ends that. A code field that shows its text always gets
a card of its own.
Nunchiro locks the app before it fills, as after a hand-back, so the owner presses the sign-in button themselves.

### `nunchiro hands windows <app>`
Lists the app's windows. With labels only, each is `Window <number>`.

### `nunchiro hands snapshot <app> [--window <title|number>] [--tree]`
Prints one window's controls, each with its number, and its text when the owner allowed that. `--tree` adds the layout.
With labels only, `--window` takes a number and no title.

### `nunchiro hands press <app> <snapshot> <index> [--wait <0..45>]`
Presses a control. One that commits (send, delete, save) asks the owner first, and a yes runs it once. One that pays is
never pressed.

### `nunchiro hands set <app> <snapshot> <index> --text <text>|--stdin [--wait <0..45>]`
Writes text into a field. A password field is refused.

### `nunchiro hands select <app> <snapshot> <index> <option> [--wait <0..45>]`
Picks an option of a menu button, list or tab group by its label.

### `nunchiro hands menu <app> <snapshot> <item>... [--wait <0..45>]`
Picks a menu bar item by its path, one word or quoted phrase for each level.

### `nunchiro hands scroll <app> <snapshot> up|down`
Scrolls the window one page.

### `nunchiro hands batch <app> <snapshot> --file <steps.json>|--stdin [--max-steps <1..5>]`

Runs up to three safe steps by default under Smooth or Trusted app. Each step uses a control in the same snapshot.
Supply a JSON array such as `[{"verb":"set_value","index":2,"text":"Draft"},{"verb":"press","index":3}]`.
A selection uses `{"verb":"select","index":4,"option":"List"}`. A batch stops at the first refusal, window change,
uncertain result or 20-second deadline. The reply lists `executed`, `stopped`, `may_have_run` or `not_run` in input order,
with a stop reason and a compact snapshot when available. Never retry an uncertain step. Check a fresh snapshot first.

### `nunchiro hands highlight <app> <snapshot> <index> --cue <look|click_here|type_here>`

Briefly points to a visible safe control without acting. The owner can also preview a Step or payment card in the
Mac window. The payment ring is grey and has no text or action.
