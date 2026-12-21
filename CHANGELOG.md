# Changelog

What changed for people who use Nunchiro. Newest first. Nunchiro is in development; expect breaking changes.

## 1.0.100

- Auto-advance now notifies the team lead to replace a stalled seat before raising an owner stall card, re-validates seat and task state before raising stall cards, and retires orphaned stall cards when a seat is removed.
- New `nunchiro task seats ask|edits|auto`: a place's seats can now run in auto mode. A seat never gets more than the session that starts it, never full access through `auto`, and never a skip or bypass flag below full access. New places still start at `ask`.
- A seat whose name only starts with "review" no longer counts as read-only: only a read-only start makes a seat read-only, so such a seat now counts as the task's one writer.
- The event journal (`nunchiro events --history`) also records `would_alert`: what a new stall watch, running quietly beside the current one, would have said. It sends nothing; setting the feature `orch.kernel` to `"off"` stops it.
- Add M2 Phase 1 Work Item CLI commands (`task settle`, `task review`, `task wait`/`resume`, `task ask`/`answer`, `task link`/`unlink`, `task take`/`hand`, `task profile`, additive `task new` and `agent start` flags, `task show --json` lineage/status/next_actor, and `task_settle` MCP tool), K5 `may_verdict` enforcement, pre-write secret redaction, and the `REPORT.md` `STATUS: done|failed|blocked` signal shim.
- Fix a time-of-day flake in the budget upgrade schedule test that failed between 09:00 and 11:00 UTC by choosing a daily schedule hour 12 hours away from the current UTC hour.
- **Orchestration M2 Phase 1 (O2-08):** Added the three-step close guard (`K9`) with off-lock PR refresh, `seq` concurrency checks, and `orch.close_guard` (`"warn"` default in Phase 1, `"enforce"` opt-in), physical checkout-key writer lock (`K4`) blocking symlinks and shared `.git` dirs, `nunchiro task prove <id>` with `Place.proof = "claim" | "core"` and `--receipt` on `task done|drop`, bounded macOS Seatbelt read-only checkout enforcement (`orch.seatbelt`, `"off"` default / `"on"` opt-in; ACP `fs/write_text_file` refusal always active), and PR #495 follow-ups (preserving writer `REPORT.md` shims across non-writer check-in coalescing and sanitizing/fencing all link types in review briefs). Hardened after an independent audit: a board move into Done closes a task only when the board itself allows the move (a `board put` into Done is checked too); every live writer holds its checkout, seated or not, a folder with a `.git` that git cannot read refuses a writer outside Home, and a plain folder outside any repository takes one writer at a time; `--follows` can no longer hide a running worker from `task done`; read-only seats stay read-only when staffed as Codex, resumed or switched to another model, and the Seatbelt profile also protects Nunchiro's own settings and ledger; `task prove` and `proof = "core"` count untracked files and see a judge or proof rule changed while they ran.
- Work items now appear directly on the Board and are automatically created when an agent creates a worktree or opens a pull request (can be turned off with the `orch.items` feature setting). Code items place themselves from live session, review, and wait state (keeping Waiting separate from Needs decision), while dragging pins a card until its status changes, owner drops to Done support Undo, linked worker sessions deduplicate onto their item card, and the Details/History panel displays links, custody, next actor, and item events.
- Places now have orchestration profiles. `nunchiro task profile interactive|classic|unattended --project DIR` picks one, and `nunchiro task policy list` shows the rules in force. Unattended places review clean turn ends, forward review notes, close idle seats, replace a stalled builder only after its old process is proven gone, and ask you when a usage limit is reached or a rule hits its limit.
- In an unattended place, a tool permission prompt that no one answers for 10 minutes is denied with a short note to the agent. Outbox cards, outward requests, plans, questions, dialogs, folder trust, sign-ins and merge cards always wait for you.
- A builder that tries to end its turn with uncommitted changes is asked, at most twice per revision, to commit or revert first.
- `nunchiro schedule set <id> --precheck "<command>"` runs a short check before each scheduled run; when it fails, the run is skipped and no agent starts. A schedule held because its last run's end was unknown resumes once the core sees that run end.
- Text from webhooks and GitHub triggers now reaches agents fenced and labelled as information, not instructions.
- The item-level stall and deadlock watch is now live by default (`orch.kernel = "live"`), replacing the periodic team heartbeat and automatic resend of held messages. Delivery holds and usage limits no longer raise stall cards; unknown holds over 5 minutes and third-step escalations write a single Digest line. Setting `orch.kernel` to `"shadow"` rolls back to the previous auto-advance behavior with shadow logging, and setting `"off"` disables both the watch and the policy pass.
- Added a 3-strike start breaker per worker lineage: three consecutive failed starts or crashes without a completed turn pause automated replacements and ask you to step in. A worker's own `task settle --outcome failed` does not trip the breaker; resetting as owner or failing over to another account clears it.
- Added `nunchiro agent failover <seat> [--account <label>] [--model <m>]` to continue a seat on another permitted account (caller's own, place account, or owner-configured place failover list) or switch its model in place, wired to unattended quota failover policies.
- New places now default to `auto` seat permissions (safe auto mode, never full access, with outward actions still asking you) and the `interactive` orchestration profile (no background policies until you choose `unattended` or `classic`). Existing places keep their saved seat permissions and `classic` profile.
- Settings > Team > How this place works now offers `Auto` alongside `Ask first` and `Edit files` for what seats may do.
- Removed legacy auto-advance, heartbeat, automatic resend, and `REPORT.md` status-parsing shims now that the live item watch, policies, and explicit task signals replace them. Existing ledgers and boards stay loadable without migration steps.
- Seat presets in `roles.json` now seed `Builder` and `Reviewer` once as removable presets, allow non-shell agent kinds beyond Claude and Codex, and drop the retired role-proposal stub.
- Trimmed the default orchestration guide to a concise autonomy-first workflow while moving legacy level, brief, and report templates to `nunchiro skill get classic`. Because `levels.md`, `brief-template.md`, and `report-template.md` now live under `classic/` (`nunchiro skill get classic`), custom copies at the old `orchestration/` paths are no longer loaded automatically.
- Settings > Projects (in a project scope) now lets you choose or reset the project default branch, used both as the starting branch for new worktrees without `--base` and as the project's default branch for merge rules.
- Settings > Environments now includes a "Mute alerts from this environment" toggle on each remote environment row, synchronized with Settings > Notifications.
- Remote agent starts, model switches, and remote `serve restart` now wait for the operation's full reply window over SSH instead of cutting off at 6 seconds and leaving work unreported on the other Mac.
- ACP sign-in now skips redundant version and session probes during its pre-check and reports the actual handshake error if initialization fails.
- Allow long local ACP shell commands that fit without truncation to auto-allow after scanning the full command, fail closed when a large request is truncated, and refuse oversized or truncated approval requests immediately instead of showing a cut card.
- `gh pr create` and `git commit` no longer ask for publish approval when a quoted title or body contains `#`, single-quoted backticks, or words such as "release notes" alongside a separate step.
- New installs now open agent browser spaces in a sealed per-space data store by default instead of sharing the owner's built-in browser logins and cookies; closing a space or restarting the app removes its sealed store.
- Existing installs keep their current shared behavior until you decide via a one-time Decisions card ("Agent browsers share your logins today. Seal them?"), and Settings > In-app browser adds a Sealed / Shared toggle with a warning banner while agent browsers share your logins.
- Bots can now use custom portraits uploaded from the Bots view (PNG, JPEG, HEIC, or WebP up to 10 MiB) or proposed by a bot for your approval in Decisions. Uploaded and proposed images are converted to 256×256 PNG with metadata removed before saving, and existing bot settings remain compatible across versions.
- Managed `SKILL.md` diff cards (`nunchiro skill propose` / `nunchiro skill undo`) with strict frontmatter, diff-size, secret, and context-budget checks, compare-and-swap apply with 30-day rollback backups, opt-in night drafts from clean lessons only, and Track Record regression revert proposals.
- Align recent Board, Bots, Browser profiles, Extensions, Machines, Projects, Providers, and Settings translations with the UI terminology guide across Korean, Japanese, Simplified Chinese, Traditional Chinese, Spanish, French, and Portuguese, and expand automated glossary and regional tag checks.
- Added a declarative starter bot template gallery (`Templates` in the Bots view, `nunchiro bot templates`, and `nunchiro bot install`) backed by pure-data template bundles with strict manifest, file, and Reach validation.
- Installing a template stages a single approval card in Decisions showing every part to be created, with routines and triggers off by default and newly installed routines starting paused. Nothing is written until you confirm on your Mac, and any failure rolls back cleanly.
- Added zero-token diff-aware `alongside` routines (`nunchiro routine list|status|set|clear`) stored in an owner-only HMAC-SHA256 sealed sidecar (`schedule/alongside.json`) without changing existing `schedules.json`. Routines skip unchanged scheduled runs with zero tokens within `min_force_hours`, wake with compact keyed diffs while preserving cached records for temporarily unavailable sources, and handle spring-forward and fall-back daylight-saving transitions explicitly.
- Bots can keep built-in pages (brief, loops, spend, list, report, fleet): open one from the bot's detail in the Bots view, see what changed since the last update, and ask the bot about it from the page's prompt bar. Numbers on a brief or loops page are counted by Nunchiro, never by the bot.
- A web widget can show one built-in page: name it with `page = "<page id>"` in `widget.toml`, and the widget's `data` call reads that page's current data, read only.
- `nunchiro agent read` (and the MCP `agent_read` tool) now reads an ACP agent's chat: `screen` gives its messages as `user:` and `assistant:` lines with the turn state last, and `transcript` gives its chat events as JSON lines. Before, the screen read came back empty and the transcript read failed. After the agent ends, the read says its chat is not kept.
- Nunchiro no longer refuses an ACP agent's request to edit a file of about 20 to 60 KB as too long. Larger requests are still refused as before.
- The quick check that runs after an agent CLI updates itself no longer waits behind a long-running session, so new seats on the new version are not held behind that session.
- A message with two lines, yours or automatic, is no longer left unsent in an agent's input box, and a message left there no longer blocks every later message to that agent.
- A bot's page now shows only waiting cards from its own project (a Home page still shows any card), and `nunchiro page put` refuses a `card:` reference to another project's card. Two projects whose folders share a name are no longer treated as one place.
- A page update now replaces the whole page in one step, so a reader never sees new data under an old title, and never a page without data.
- A page whose `data.json` got a second name from a duplicate-file tool can be updated again (the update writes a fresh file; it never writes through the link). Reads still refuse such a file.
- Asking for another bot's page always answers "no page", also when that page is damaged or in the middle of an update.
- A message from another agent (such as a worker telling its lead it is done) is no longer lost when Claude Code shows a faint prompt suggestion such as `/compact` in its empty input box. Before, Nunchiro read the suggestion as typed text, refused the message as a slash command, and dropped it without a retry. A refused message is now also written to the core log with its reason.
- An agent started in a git worktree you made yourself (`git worktree add`) now follows its repository's "answer permission asks" setting, unless that worktree has its own setting. Before, its read-only asks waited for you.
- The "answer permission asks" setting now keeps its two effects apart inside Nunchiro: agents answering a project's cards, and Nunchiro allowing an ACP agent's asks by itself. The one switch still turns both on and off together, and existing settings keep both.
- Bind bots to dedicated named browser profiles with per-profile host allowlists in Settings > Browser: in Home, bound bots open only their assigned profile store (never your built-in store), refuse off-profile navigations and popups, start fresh with no cookie migration, and immediately close open views and drop queued browser actions when a binding is changed or revoked.
- Add seat reach isolation, off by default: turn it on with `life.reach` set to `"on"`. When it is on, a session that can load a connector or server that looks private (mail, calendars, files, notes, messages) or that Nunchiro does not know gets no open web browsing. Sessions whose connectors and servers are all known developer tools keep the sealed browser and existing named profile picks.
- Extend Home seat confinement across Codex and ACP runtimes with a macOS Seatbelt write sandbox (limiting writes to `<home>/daily-workspace/`, owner-granted folders, runtime config directories, and `core.sock`), developer credential environment stripping, fail-closed startup when Seatbelt is unavailable, and Home-seat confirmation prompts for `osascript`, `shortcuts run`, and `open -a`.
- An older `nunchiro` command (`agent list`, `status`) keeps working against a newer Nunchiro whose waiting items include a kind it does not know, instead of failing the whole command.
- The core now sends every waiting ask in one shape (`asks` in a snapshot), built for the device that reads it: a paired browser gets no Outbox send's exact call or evidence, no raw owner items and no yes it could not give, and is pointed to the Mac instead.
- A task question an agent asks now shows in that agent's chat and in Decisions, with a button per option and a line for your own answer; one answer is sent even when both are open. The answer strip no longer offers "Not now" for it, which used to decline the question without telling you, and points you to its chat.
- A task question an agent asks (`nunchiro task ask`) can be answered with any of its options, or with your own words; hidden and control characters in the question are dropped before you see it. An answer to a question the task has already moved past now says "this question is no longer open" instead of being dropped.
- An agent's click or key that would send, post, delete, confirm or order something in the browser is no longer pressed on the agent's word. The app reads the control from the live page and pictures it. The owner gets a Step card with the control's words, the form's plain fields, the page address and the picture, and the bot's own note is shown apart. Hold to allow it once: it runs only while the page is unchanged, and a card left unanswered for 30 minutes counts as No. The session rests while it waits and resumes on the answer.
- A control that can pay is never pressed and has no yes anywhere: the owner gets the page and pays by hand. On a page with a payment field, a wallet button, a payment frame or an amount next to the control, every click, and Enter or Space on a control, counts as paying, whatever its words or language. Amounts are read with the sign or currency code before or after the number (`19,99 €`, `CHF 20.00`), and pay words are read in German, French, Spanish, Portuguese, Italian and Dutch too.
- A button whose words are not plainly harmless, Enter in a message box outside a form, and a key pressed while the focus is inside a frame or a closed component all ask the owner with a Step card instead of running.
- In a space bound to a named browser profile, the agent asks for a Lease (`nunchiro browser lease <host>`) before acting on a page. A lease covers that exact host for up to 30 minutes and 20 actions that ran, never a commit, and ends when the owner takes control; Hand back waits until the lease has ended.
- Every owner card, the Design card included, now says what outside content its session read first ("after reading: web"); a session that ran a browser command counts as having read the web.
- A session waiting on its Step, Lease or pay card counts as waiting: it is neither nudged nor closed while the card is open. A card's picture is deleted with its card.
- The Step, Lease and pay cards and their refusals read in all eight languages.
- Once a conversation has read outside content (mail, the web or another tool's results), only you can allow its permission requests. With the project's permission answers on, another agent can still deny such a request, but it can no longer allow it. This applies to what the asking conversation read and to what the answering one read, from the moment it reads it.
- With the switch on, the core still allows an ACP agent's safe permission asks by itself until the agent reads outside content. It watches the agent's own tool calls: a fetch, a command such as `curl`, or a call that finishes without showing it stayed local stops it at once, and later asks wait for you. A conversation resumed from one that read outside content starts that way too.
- After outside content, a permission card no longer offers "Allow for this session", so a new rule can't be added without you seeing the request again.
- The session permission card now says what was read too ("after reading: web"), like every owner card. The line is plain grey text, not a warning colour.
- Across your Macs, a request forwarded from another Mac carries what its conversation read. A conversation that read nothing from outside can still allow a safe request on the other Mac with the switch on; one that read outside content forwards no allow, as an answer or as keys. A Mac on an older version counts as having read another tool's results.
- A bot template card staged by a conversation that read outside content starts with nothing ticked: you pick each part, and an answer that names no parts installs nothing.
- Added `ARCHITECTURE.md`, public ADRs (`docs/adr/0001`–`0005`), and build-free architecture ratchets (`architecture/layers.toml`, `scripts/arch-edges.py`, `scripts/arch-ratchet.py`, and owner-keyed `scripts/fn-sizes.py`) wired into CI lint.
- Claude sessions no longer refuse a tool call now and then when the Mac is busy. Nunchiro's hooks had only 2 seconds before Claude Code stopped them; they now have 5.
- An artifact card for a file whose path has `..` but stays in the session folder (for example `wt/../reviews/a.md`) now opens, instead of saying the file is outside the session folder. A turn's file list now keeps files the agent wrote anywhere in the session folder when it works in a subfolder such as a worktree, so View in Diff shows that turn's files. Paths that climb above the session folder or go through a link that points outside it are still refused.
- An agent can now start an ACP agent with `--model` and `--effort` (`nunchiro agent start <name> --agent acp:<name>`), as the owner already could: the values are set once the agent lists its options, and one it does not list leaves its own and says so in the chat. Before, a start from inside a session with either option was refused.
- The MCP `agent_start` tool takes `agent` (`acp:<name>`) in place of `kind`, so an MCP client can start an approved ACP agent, with `model` and `effort`.
- Starting or prompting a seat with `nunchiro agent start --prompt`, `nunchiro agent prompt` or `nunchiro agent send` no longer asks the outward question only because the prompt text mentions an outward word such as a package release. The command around the text is still checked; `agent start --prompt` only quiets seats with an explicit non-shell target (`--kind claude|codex` or `--agent acp:<name>`), while shell defaults, `--preset` alone, `--kind shell`, unknown flags, `--` passthrough arguments, shell glob characters (`*`, `?`, `[`) in kept arguments, and text starting with `!`, `/`, `#` or `&` still ask.
- A session no longer reads as working after a slash command Claude answers itself (`/clear`, `/reload-plugins`, `/reload-skills`, `/autocompact`, `/goal`, a failed `/compact`): the command's reply ends it, and a command whose reply never arrives ends after two quiet minutes. A `!` command's output no longer starts a turn, a skill started with a slash command is read as a command, and a compaction's summary no longer shows in the chat as your message.
- Claude sessions now register `PreCompact` and `PostCompact` lifecycle hooks, expose a shown-only `attention.compacting` status without marking idle compactions as active turns, and safely adopt the new conversation id on `/clear` or compaction when `SessionStart` arrives from the session's verified folder.
- Remote sessions now keep durable sticky routes across core restarts: `nunchiro agent read`, `prompt`, `wait`, `close`, and `answer` route to the session's machine without repeating `--machine`, clear when that machine is unlinked, and report `session <id> is on <machine>` when an explicit `--machine` disagrees.
- Starting a remote seat with `--item` now attaches the seat to the local task board instead of failing with a remote forwarding error.
- Added read-only machine health snapshots (`health` on machine listings), read-only remote folder discovery (`nunchiro projects folders --find`) that reports matching checkouts for confirmation without auto-mapping, and a concise fleet summary in lead prompts when writable linked machines exist.
- Added optional `machine` and `needs` inputs to the MCP `agent_start` tool (both `machine: "auto"` and non-empty `needs` / `--needs` reply `not available yet` until automatic placement ships) and added the read-only `machines_list` MCP tool.
- Claude sessions now base the context ring, context widget, and handover threshold on Claude's reported context fill (while keeping token counts in the tooltip), skip synthetic zero-usage lines mid-turn, and refresh the active context ring every 30 seconds while working.
- Outside-content shell detection now parses statements and checks program-position commands (unwrapping env assignments, common execution wrappers, and bounded `sh -c` recursion, while failing closed to whole-text scanning on unparseable shell shapes, shell globs in command position, and dynamic wrappers such as `xargs`, `find -exec`, `eval`, and `source`), preventing false-positive web taint from prompts, commit messages, and quoted arguments. On non-Home coding project seats, plain named-remote `git fetch` and `git pull` (with `-C <dir>` and safe sync flags only) stay clean across live hooks, ACP tool calls, and journal replay, while Home seats, URL/path remotes, unsafe git flags, `git clone`, `git ls-remote`, and `git submodule` continue to mark web reads.
- Install runtime on the Antigravity card now installs Antigravity 1.5.28, a single program checked by size and SHA-256 before and after unpacking, with its own updater turned off. A 1.4.1 runtime installed earlier keeps working, its card shows that 1.5.28 is available, and a runtime folder nothing uses any more is removed.
- Antigravity 1.5.28 sign-in shows its Google link in Nunchiro instead of opening a browser, as earlier versions did.
- The Codex row can update a Codex installed with npm. A Codex installed with Homebrew shows the command to run instead. Nunchiro never runs Homebrew.
- A tool's Version section names any other copy of the same program on the PATH that Nunchiro does not use, with its version.
- A permission request left unanswered for more than 30 minutes can still be answered from its card, for up to 12 hours. Before, a long or multi-line request could then only be answered in the agent's terminal.
- A Codex publish or send request now waits up to 12 hours for your answer before it is refused (30 minutes before).
- Add `machine-meta.v2.json` machine policy store (with `machine-meta.v1.json` downgrade shadow, unknown-field preservation, narrowing-only `when` conditions with built-in `on_battery` and `disk_low` defaults, and reserved `signals` schema).
- Add 5-level `LinkAccess` including fail-closed `Read only` enforcement (absent from both v1 granting stores, fail-closed widen/narrow write order, exhaustive `is_read` check across all remote send paths with `read_only_link` refusal, `Updating access` transition lock, and exclusion from writable fleet totals).
- Add `Request::Links`, link/policy/folder/proposal operations (`nunchiro machines set|when|link|unlink|propose`, `nunchiro projects folders --set|--remove`, `nunchiro projects runs-on`), `Place.runs_on`/`Place.needs`, and `excluded` folder tombstones.
- Multi-machine starts now support opt-in automatic placement (`--machine auto`, project `runs_on: any`, or fleet default `any`), dry-run inspection (`nunchiro place explain` and MCP `place_explain`), capability matching (`--needs`), and a `placed` summary on every start reply.
- Sensitive seat classes (Home bots, private bots, the chief of staff, Leads, Hands, Pay, and browser profile-bound seats) stay on this Mac through one core `local_only` check; naming another machine is refused with `local_only`.
- A lost or ambiguous remote start reply now returns `start_outcome_unknown` and reconciles on the same destination by launch receipt without retrying elsewhere, while balanced starts retry at most two other candidates only after definite pre-side-effect refusals (`capacity_full` or `offline`).
- Newly added Codex models and reasoning efforts in Codex's local model cache now appear automatically in Settings > Providers, Team, Worktrees, and the model picker when opening those views, completing a provider update, or returning focus to the window, without restarting Nunchiro.
- Split storage now drops only invalid or duplicate entries instead of clearing all splits across sessions and windows; Browser splits render the session browser space with single-mount protection and survive reload, dropping the Terminal icon starts a new shell split, the split chooser offers an explicit Agent terminal (PTY) option (migrating previously stored terminal splits on read), and non-layout pseudo splits no longer show a pin button.
- macOS: follow System Settings > Accessibility > Display > Reduce Transparency live across translucent surfaces and menus.
- macOS: add File (Close Tab, Reopen Tab, Stop Session), Edit (Find, Find in Files…), and View (Show/Hide Sidebar, Show Title Bar, Show/Hide Toolbars) system menu bar items without overriding custom shortcuts, title-case Quit and Stop All Agents, and vertically center window traffic lights in the title bar.
- **New tab popover:** Remember approved ACP agents from the previous opening so they appear immediately while the core re-detects them.
- When the shown session's tab leaves the strip without a close (an ended teammate seat replaced by its new seat), the tab before it now shows; before, no tab was selected and the window kept showing the ended session read only.
- Desktop workspace layout now keeps the default composer and any waiting answer strip inside the chat column alongside splits, and hosts Terminal, Browser, and Preview inside each side's single sidebar slot so at most one bar icon per side is lit.
- Clicking another bar icon hands back full-size Browser automatically, automatic opens never replace an open sidebar widget, and Files tree clicks reuse a single center Preview tab while capping the workspace at three columns.
- Diff now shows all changed files in one scrolling view by default, with toggles for All files / One file and Diff / Full file, per-file Viewed folding, a compact file picker (or collapsible file tree on wide panels), collapsed untracked files, and softer dark-theme highlights.
- Files now shows semantic file icons, tinted folder colors (normal, dot/config, and gitignored) with Chevrons as an option, and a search bar at the top.
- Chat changed-file cards now label gitignored files, hide Open for files outside the session folder, focus the clicked file in Turn files Diff, and avoid text overlap in narrow panes.
- Press Space on a file in Files for a floating Quick Look preview you can resize from any edge or corner, switch between Default and Large, and lock; ↑/↓ steps through files, Esc or Space closes it, and Enter opens the file in the tab.
- Synced the desktop app to the deeper dark surface palette (`#101114` page, `#16181c` panel, `#1d2026` raised, `#262a32` hairline) along with tool-symbol and tree row grammar tokens.
- Raised secondary text contrast across chat, history, composer menus, queues, pickers, and settings from faint icon grey to readable muted text (WCAG AA), and replaced half-pixel calculated font sizes with clean scale tokens.
- Added native macOS selection and cursor defaults (non-selectable window chrome with default arrow, text selection restored in chat transcripts, code blocks, terminal, diff, previews, banners, and inputs, pointer cursor on links), and expanded tab close-button hit targets to 20 px.
- The Diff header now fits a narrow side panel: the scope tabs, "All files | One file", "Diff | Full file" and the viewed count wrap onto a second row instead of being cut off, and the Commit button and Refresh stay whole.
- Each file in the Diff names the file first, in bold, with its folder in muted text after it. In a narrow panel the folder shrinks first, so two files in the same folder are always told apart.
- The Files "Search files" box is one clean field again, without a second border drawn inside the first.
- Installing or upgrading Antigravity from Settings no longer asks you to approve it a second time: the runtime you just installed, whose download matched its pinned checksum, starts approved. Any later edit to its `agents.toml` entry still asks again, and agents you add yourself still need your approval.
- **Settings > Providers:** Show crisp vector brand logos for Claude, Codex, and Antigravity in the provider list, detail header, and new-session popover instead of letter monograms.
- Unified permission mode names across Claude, Codex, and ACP agents into five standard levels (Manual, Accept edits, Plan, Auto, and Full access) mapped from a single core definition.
- Added startup permission mode storage and launch handling for ACP agents alongside Claude and Codex.
- Enforced the synced `Allow Full access` core setting across session starts, startup defaults, Home chief modes, and linked machines while preserving existing machine link levels when turned off.
- Bottom status bar now shows a quiet clickable chip when installed provider CLIs have updates available, opening Settings > Providers directly.
- Settings > Providers now shows a numeric update badge on its sidebar entry, inline update badges on outdated provider rows, and an opt-in idle auto-update toggle (off by default) that updates supported tools only when no live sessions of that tool are running and never touches Homebrew Cask installs.
- Remote SSH sessions now render full Chat View, Context Ring, Side Chat, Permission Chip, Diff, and Files parity over the owner's SSH relay, with raw terminal access in the PTY tab and graceful raw-terminal fallback when a remote machine runs an older Nunchiro version.
- Settings has a new Permissions & Approvals page: the Allow Full access switch, a Pause everything button (hold it for 0.3 seconds with the pointer; the keyboard runs it at once), and the Home chief of staff settings that were on the Assistants page. The chief's name is now changed at the top of its page in Bots.
- Pause everything is also in the command palette. It stops every working agent and switches off this Mac's schedules and triggers. It does not hold back a new start.
- The Permissions page is now called macOS permissions.
- `nunchiro diagnose` now shows four security settings, and warns when one holds a value it does not know.
- Settings pages now use one set of names: **Machines** (was Environments) and **Needs you** (was Your turn) wherever the state is named.
- The duplicate Paired machines card is gone, and Machines is the one place to see every machine.
- Reporting (what comes to you as a card or a digest line) moved from Team to Notifications.
- Two new opt-in themes, Warm Charcoal (dark) and Stone Light, are in the theme gallery under Show all. Your current theme does not change.
- Choosing a default machine for a project is refused until the project has a folder on that machine.
- Redesigned Settings > Usage with three focused tabs (`Cost`, `Tokens`, and `Limits`), clickable provider spotlight cards (`Claude`, `Codex`, and `Antigravity`), a responsive `Trend` / `Bars` chart with peak and average cues, and a range-synced Breakdown (`Model`, `By Hour` / `By Day` / `By Week`, and `Project` with worktree rollup and provider-colored mini-bars).
- Classified Codex 5-hour and 7-day rate-limit windows strictly by window duration rather than response slot order, exposed additional model-specific Claude statusline weekly windows while hiding absent 5-hour windows, and moved Codex reset preferences into a collapsible disclosure inside `Usage > Limits`.
- Wired ACP `usage_update` notifications into the live session context ring (`Context %`) without accumulating occupancy deltas into token history, while keeping Antigravity account quota bars honestly omitted.
- Settings > Machines shows This Mac as one calm card until another machine is linked. With 2 to 8 machines it draws a map with an arrow and an access word for each link; with 9 or more it shows a list with filters and a fleet total that leaves out Read only machines. One row sets where new work runs: This Mac (the default) or Any ready machine.
- Linking a machine is one dialog: pick the machine and one of five access levels (Manual by default). Before you press Link, a check shows the other machine's version, memory, cores and the project folders it found. Nothing is saved until you press Link, and Full access stays locked while Allow Full access is off.
- Clicking a machine opens its details right under the machines: what it is doing now, Max workers (empty means Automatic), Use for new work, the two default Adjust when rules, Advanced limits, its links and its connection. A Read only machine shows only what you can watch.
- Settings > Projects is now the one place for a project's folders on each machine: Runs on, a Folders table with Find folders and Use this folder, a clear No folder warning, and Needs. The project list can be filtered by machine, and shows how many machines have each project's folder.
- Once another machine is linked, a decision card says where its command runs (On <machine> · <path>), a session on another machine, chat or terminal, shows that machine's name in its header, and New tab lists a Read only machine as unavailable with the reason.
- The machine detail header in Settings > Machines now shows New session here, Test (for linked machines), and the overflow menu (`⋯`) directly without expanding Connection, widens the Role note input to fit its placeholder, adds spacing between the worker meter and count in List view, and improves empty meter cell visibility across light and dark themes.
- The Usage chart in Bars mode now renders the average reference line and label pill above the bars so tall bars no longer paint over the average label.
- A risky or outward approval card now asks you to hold Allow for a moment; a quick click shakes the button and explains, and the keyboard still allows at once.
- A permission that only the agent's terminal can still answer shows "answer in the terminal", which opens that terminal beside the chat, instead of an Allow button that did nothing.
- Permission modes use the same five names everywhere and in every language: Manual, Accept edits, Plan, Auto, and Full access.
- The composer has four triggers: @ adds files, # adds other sessions (⌘↵ opens one), / lists commands and skills in separate groups, and ! at the start switches to a bash command. Added files and sessions show as removable chips, and ACP agents get the @ and # menus too.
- Sending a slash command that opens a panel in the agent's terminal, such as /model or /config, now also opens that terminal beside the chat.
- The chat now shows a slash command and its answer as one quiet row (the answer without stray colour codes), a rule where the conversation was compacted or cleared, and "Compacting…" while a compaction runs.
- Queued messages no longer wait 15 seconds behind a slash command: the next one goes as soon as the command is done.
- The Link a machine modal in Settings > Machines is now centered in the viewport instead of anchored to the top-left corner.
- Added live mid-session permission mode switching (`session/set_mode`) and a composer permission-mode chip for ACP sessions, distinguishing live-switchable modes from launch-only modes (`Applies after restart`) while enforcing `Allow Full access` and Home seat limits in core.
- Quote code into your next message from the Diff and the file viewer: the + beside a line attaches it, and dragging across lines (or clicking a line number, then Shift+clicking another) offers one button that attaches the whole range. The quote shows as a removable chip such as `store.ts:42-61`; Esc drops a picked range. In the Diff, the button that writes a note on a changed line now shows a pencil.
- Replaced the Answer strip with an always-reserved **Needs you** tray directly above the composer that keeps a steady height without shifting chat scroll, defers incoming ask cards while you type, saves and restores your draft and selection when switching to review an ask, freezes tray order during review, and shows child session asks as Lead ▸ child.
- The start screen now takes a message: type and press Enter to start a session in the current project. With no project yet, it offers to add one. A message typed before you trust a new folder waits for your answer, and comes back if you say no.
- Open loops, roadmap updates, oversize memory notices, applied memory tidies, and failed schedule runs now stay out of the Decisions card list and appear as Receipts in Digest.
- Reversible receipts (added or closed open loops, roadmap updates, and applied memory tidies) offer an Undo button in Digest for 24 hours. If the underlying data changed afterwards, Undo refuses cleanly with "Changed after this. Not undone." (localized across all eight languages).
- Oversize memory notices in Digest include a "Tidy now" button to ask the teammate to tidy the file right away.
- Active undoable receipts and failed schedule notices are preserved when older history rolls off, and unrecognized receipt entries do not offer Undo.
- Removed the retired "Answer it on its card in Decisions" wording from the web interface and error replies.
- Warm Charcoal is now the default dark theme and Stone Light the default light theme. Settings > Appearance shows both first, next to Nunchiro Light and Nunchiro Dark; Catppuccin Latte and Mocha are under Show all.
- A theme you already have saved stays, including Nunchiro Light and Nunchiro Dark. To change to the new defaults, use the reset button beside "When light" or "When dark".
- Upgraded the Settings > Machines Map view with a dot-grid interactive canvas, drag-pan, zoom with ⌘ + scroll and `−` / `+` / `Fit` controls, auto-fit for multi-machine fleets, a status legend, curved link lines with transport cues, a quick-link `+` button and outgoing link count on This Mac, and a shared `Find a machine` search input across Map and List views.
- Record local Antigravity turn token usage and show Antigravity tokens, estimated cost, and official CLI 5-hour and weekly quota limits on the Usage page.
- Settings > Usage now aggregates spend, tokens, models, projects, and account limits across all linked Macs and remote machines (`All machines`, `This Mac`, or any individual machine), keeps offline machines visible via a local last-known snapshot cache with honest freshness cues, and deduplicates account-scoped Claude, Codex, and Antigravity limits so shared accounts are shown once using the freshest reading.
- You can now give This Mac and any linked peer machine a custom display name from Settings > Machines (including via the peer's More > Rename menu), while keeping the canonical machine alias intact for routing and SSH. Clearing or resetting the field restores the default machine name.
- The Context widget is now the Session Inspector. It shows where the session runs, an Open in editor button with a choice of app, your project scripts, the branch with its pull request, commit and changes, the project's schedules, the agents this session started, and the context, skills, plugins and MCP servers in use. Saved layouts that had the Context widget open the Inspector in its place.
- Click the context ring in the composer to open the Inspector at its Context section.
- The Inspector says when a newer agent version is installed and the session needs a restart to use it.
- The sidebar now shows two levels: projects, then the sessions you started yourself. Agents that a session started are hidden under it; the session shows a face with a coloured ring and a `· N` count that opens them in the Inspector. Turn on `Show running subagents in sidebar` in the new View menu to list the running ones under it.
- Every sidebar row now ends with the same quiet column: a time or count, then a small fixed mark for needs you, failed, working, idle or done. Rows no longer animate, and a coloured bar on the left shows the state.
- A project header now shows up to four bars: working, needs you, failed and done. A bar with one item opens it at once; a bar with more opens a short list. The done list has a `Clean N merged` button that replaces the old "Ready to clean up" line.
- With a second machine linked, the sidebar can filter by machine and group by machine. Rows on another machine carry its name. With one Mac, nothing changes.
- The floating pill that pointed at urgent rows above or below the visible part of the sidebar is gone, so it never covers the last row.
- A waiting row no longer shows the command and its buttons under it. Answer on the card above the message box or in Decisions.
- The message box now sits one step lighter than the chat, with one thin edge, in light and dark themes. In light themes it was darker than the chat behind it, and the text field inside drew a second edge.
- In the `/`, `@` and `#` menus, the picked row now has a clear fill and a thin bar on its left, so you can see it in light themes too.
- Cards in the waiting tray above the message box lost their outer frame. The coloured mark on the left still shows what needs you.
- Digest: the figures at the top line up on one line even when a label wraps. When a receipt still offers Undo, the last line now says Undo stays there, instead of "Nothing here needs a press."
- The Diff panel header keeps every part on one line and ends long names, including Korean ones, with "…".
- The leader suggestion in the sidebar is smaller and quieter: shorter text lines, small buttons, and Korean words no longer break in the middle.
- Small headings in Korean, Japanese and Chinese no longer get the extra letter spacing meant for capital letters.
- A few small controls are now at least 24 pixels in each direction: a row's `⋯` menu, a short group name in the sidebar and the `+N` count in the waiting tray.
- Added the isolated `Nunchiro Hands.app` background helper, strict inside-out signing, Unix socket peer code-signature verification, `nunchiro life` Calendar/Reminders/Notes/Shortcuts bridges with hash-pinned Shortcuts allowlisting, and main-app macOS TCC isolation warning checks.
- English UI copy now uses **Bot** / **Bots** consistently in place of Assistant and Teammate across the tree, onboarding, Home view, schedules, notes, and settings.
- **Settings › Permissions & Approvals** no longer shows the legacy four-row Home connectors section (per-bot grants replace the global switch); the `life.reach` warning row and chief-of-staff controls remain.
- **Settings › Team** now focuses on project rules, levels, and worker models, with **Open Bots** in the top bar for managing individual bots.
- Hands pane: the Stop all shortcut, the LIVE badge, the Refused and MAY_HAVE_RUN labels and the bot cursor label are easier to read.
- Hands pane: the bot cursor and its label now stay inside the picture near its edges. The frame fingerprint under the picture always shows in full, and pointing at the window name shows all of it.
- Korean text in the Hands pane step list and on approval cards no longer breaks inside a word.
- Usage scanning now gives Claude, Codex, and Antigravity independent scan budgets, skips transcript files older than the requested range by modification time, and reads the newest files first so large histories never starve other providers or drop recent days.
- Usage now follows verified user-owned symlinked top-level Claude and Codex transcript roots (such as external drives) automatically while continuing to refuse unsafe targets and symlinks inside subdirectories.
- The Antigravity card in Usage Cost and Tokens views now shows official 5-hour and weekly remaining quota percentages alongside local Nunchiro session totals, with a direct link to Limits.
- **Phone & web access** is removed from Desktop Settings and now starts off on launch (saved port and paired devices stay intact). The **Browser** page under Agents is unchanged.
- Resize the Settings, Board and Bots windows from any edge or corner; each keeps its own size, and a double click on an edge restores full size.
- Add **Window > Reload Window** (`Cmd+R`) to the macOS menu bar and a **Reload window** command to the `Cmd+K` command palette so the window can be reloaded in place without quitting.
- Settings > Skills & hooks is now Settings > Extensions, with four tabs: Skills, Hooks, Agent plugins and MCP. Each row shows which agents get it. The Plugins page is now called Nunchiro plugins.
- After you add or remove an MCP server, Extensions says so and offers to restart the open session and keep its conversation.
- The Widget library link and your widgets are now on Settings > Layout.
- A new Pull requests & merge queue view lists the pull requests of your sessions and projects, with their check state. Open it from the button at the right of the title bar or from the command palette.
- Claude sessions that are not locked or read-only have /reload-plugins in the composer's / menu.
- The session that directs a project is now called its Lead (it was Coordinator).
- Updated remaining `Settings > ...` hints across the app, docs, error messages, and CLI output to match the current Settings page names (`Providers`, `Usage`, `Keyboard`, `Notifications`, `Extensions`, `Nunchiro plugins`, and `Git & worktrees`) in all eight languages.
- Added an automated lint check that rejects any user-facing `Settings > ...` reference whose page name is not in the live Settings rail.
- Added `nunchiro tree list|remove|prune` to inspect and clean up sidebar tree projects (including missing folders) through the running core RPC, with live WebSocket `tree` broadcasts so open windows update immediately without reloading.
- Session snapshots now include core-computed `children` and `by_machine` descendant counts (across nested child seats and running provider-native subagents), driving sidebar Lead count pills, urgency rings, and smart machine pins without extra client reads.
- Working sessions now expose a concise, redacted `attention.activity` summary inline on the chat working row and in sidebar row tooltips without changing row height or tabular alignment.
- Project headers now include a read-only `⋯` location popover showing folder paths, per-machine status, expandable start targets, and a link to Settings > Projects.
- ACP sessions now forward explicitly granted, sealed stdio MCP servers with resolved absolute executable paths in `session/new` and `session/load` (`mcpServers`), logging any dropped entries and keeping Inspector's `effective_grants` and `Native MCP` state readout in sync with what was sent.
- Multi-machine sessions now record non-default placement provenance (`placed_by`) — persisted across restarts and resumes for local sessions and cached in hub memory for remote sessions — and display a localized `Placed by` readout inside the Session Inspector location strip.
- Saved `layout.toml` files referencing the retired `agents` widget kind are now pruned cleanly on load in core so older layouts open without error and never re-emit `agents`.
- Accessibility pass: the counts on an open project's status bars, cached Antigravity quota pills, and the reasons a machine cannot start a session or a remote branch cannot change now stay readable; the start list keeps those machines reachable with the keyboard.
- The Link dialog in Settings > Machines keeps Tab inside the dialog and returns focus to the control that opened it; a machine card is now announced with its status.
- The project and agent menus on the landing page show a focus ring for keyboard users; the Inspector schedule switch uses the same ink look as the Settings switches; small buttons reach the 24 pixel target size.
- A very long machine name is cut with an ellipsis in the project location popover, and two missing spacing and divider values are fixed.
- The Working and Compacting lines in chat, and the Working mark on board cards, the room and dialogs, no longer spin; only the plan strip does.
- The start picker no longer shows a "Pinned" chip on This Mac when no machine is pinned. The chip now appears only beside the machine that "Runs on" pins.
- Antigravity quota chips on the Usage page wrap onto a second line instead of cutting off the 7-day number.
- The "Applying settings for" strip in Settings spans the whole page in one row, instead of a narrow stacked box.
- The empty "Your plugins" card now has room around its text and shows the command in the code font.
- A session name in the sidebar no longer touches the count or machine pill beside it.
- When the Inspector is open, the "Show live PR status?" question in the chat header keeps its "Turn on" and "No thanks" buttons visible and clickable.
- Allow bracketed-paste multi-line prompts sent to Claude sessions to contain inner `//` comment or multi-segment `/path/...` lines after an earlier visible line, while continuing to refuse slash commands and ambiguous leading-slash lines.
- Include the started session's id and label when `nunchiro agent start --prompt` fails to send its initial prompt.
- Read-only `grep` and `rg` searches with `2>/dev/null` no longer trigger publish approval cards, and single-quoted literal `${` search patterns in `rg`, `grep`, and `git grep` are no longer marked risky.
- Queued worker updates are now canceled automatically when the worker resumes, starts a new turn, or closes, instead of being delivered after the lead finishes its turn.
- Extended the CLI reply wait for `Close` and `SessionTidy` requests to 30 s (and the remote SSH close limit to 25 s) so slow session shutdowns finish cleanly, and replaced raw OS socket read-timeout errors with a readable timeout message.
- ACP sessions now support read-only Side chat and conversation Fork from any message (while keeping `/rewind` Claude-only), with ACP assistant replies included in handoff and Side chat previews.
- `nunchiro agent` commands (`get`, `prompt`, `send`, `read`, `wait`, `send-keys`, `cancel`, `close`, `failover`, and `--to`) now resolve unique `>= 6`-character hex session ID prefixes in addition to full session IDs and labels, refusing ambiguous prefixes or label-vs-prefix collisions and reporting `agent not found` when no visible session matches (`nunchiro session close` remains exact full ID only).
- `nunchiro agent prompt` and `nunchiro agent send` now tell you when a prompt is queued (not yet delivered) and print the exact `nunchiro agent cancel <session> <send-id>` command to drop it.
- Ambiguous agent name errors now clean hidden formatting characters from echoed names so terminal output stays readable.
- **Send now for ACP agents:** Sending a message right away while an ACP agent is working visibly queues it, asks the agent to stop its current turn, declines pending permission prompts while stopping, and delivers your message once the turn ends.
- **Switch model or effort while an agent is working:** Picking a different model or effort for Claude, Codex, or an ACP agent during a turn schedules the change for when the current turn finishes, shows a pending indicator with cancel, and keeps queued messages, unsent drafts, and active worker notifications across Codex and Claude Fast-mode restarts.
- **`nunchiro session send-text` for ACP agents:** Sending text to a running ACP session delivers it directly as a prompt, with Escape stopping an active turn and unsupported control keys returning a clear error.
- Starting a worker from inside a session (`nunchiro agent start` and `nunchiro task staff`) now returns a `next` hint telling the session to end its turn instead of waiting or polling because Nunchiro wakes it automatically when a local worker ends a turn, asks, fails, or exits (and tells it to check remote workers with `agent get`). Outside a session the output is unchanged.
- `nunchiro agent wait` keeps its stdout, states, and exit codes unchanged, and prints a stderr reminder when called from inside a session on its own local worker. Updated the built-in worker and lead guides and MCP tool descriptions for `agent_start` and `agent_wait`.
- Sessions that are ready for your next message while background workers are still running or waiting on you now show a calm "ready to chat" status in the chat header, a clickable bar above the input box that opens the worker tree, and matching sidebar tooltips.
- A long "Not switched" reason or a long queued model name beside the model picker now wraps onto more lines instead of being cut off.
- In a narrow pane such as Side chat, the empty chat's headline now stays inside the pane, even with a long project name.
- A long model name no longer runs out of a narrow message box; it ends with an ellipsis.
- Closing the last session in a deleted folder, temporary `.scratch/` workspace, or linked git worktree no longer keeps it in the project sidebar as an empty ghost project, while preserving existing pins, groups, and custom names.
- Worktree auto-clean now records and surfaces the exact reason a merged worktree was not removed yet (such as untracked files, `.scratch/` leftovers, uncommitted changes, or an active session) in worktree status details and logs.
- `nunchiro agent start --worktree` now allows up to 30 seconds for `git worktree add` so starting a worktree session under heavy CPU load does not time out at 10 seconds, while keeping the 10-second bound for other git worktree calls. When a worktree start fails, rollback now removes both the worktree folder and the `nunchiro/<id>` branch created by that launch without touching pre-existing branches.
- Read-only CLI snapshot commands now tolerate evolved owner asks, ask views, taint sources, and core problem variants from a newer core without failing the whole snapshot, while keeping unknown asks fail-closed on approval paths.
- Updating or launching an installed `Nunchiro.app` now atomically refreshes an existing stale `~/.local/bin/nunchiro` symlink or old copied Nunchiro binary to match the active app bundle without touching unrelated user files.
- Upgrading from v0.1.0 now completes cleanly even when the desktop window is open or a browser-isolation prompt is pending.
- First window: once an agent is signed in, the start screen offers "Set up with AI (2 min)". It opens a chat in Home where the agent asks four or five short questions, then recommends folders, approvals, starter bots and a second Mac. It changes no setting; you apply each one on the Settings page it names. "Skip and start" puts the offer away for good.
- Release builds now require macOS 15 (Sequoia) or later on Apple silicon (macOS 15.2 or later for Nunchiro Hands Screen Recording features).
- Approved script widgets and board integration sources can no longer read `~/.npmrc`, `~/.cargo/credentials.toml`, `~/.cargo/credentials`, `~/.pypirc`, `~/.gemini`, or `~/.config/gcloud` inside the macOS sandbox.
- Teammate level labels in Schedules, Bots, and level menus now load and subscribe to the Codex model catalogue automatically, showing human-readable model names immediately after launch without visiting Settings first.
- Switching into the Sessions search scope from the command palette or keyboard shortcut now waits for the scope to render before focusing the search field, keeping the search input reliably focused on macOS.
- Shell sessions now send space-only composer input instead of stripping it to an empty newline.
- Opening the standalone Browser keeps the covered sidebar widget underneath so its icon or command brings it back cleanly, including when the sidebar is folded on a narrow window.
- Crash screen error text is selectable again so it can be copied.
- Settings now includes Reset buttons for idle tool auto-updates and agent browser defaults.
- Folded sidebars stay folded when a side pane is maximized instead of unfolding into the maximized view.
- Settings > Usage > Limits now deduplicates shared Claude, Codex, and Antigravity accounts across linked machines under `All machines` (matching optional non-secret account fingerprints or agreeing reset timestamps within ±120s, keeping the freshest reading and updating the `Accounts` count while keeping distinct accounts separate).
- Settings > Team replaces the 4-button preset strips for `Lead turn budget` and `Hand over at context` with compact numeric steppers (1–1000 turns and 50–95% context) plus an inline `None` toggle and default reset button.
- Settings > Machines now defaults the local machine label to the real macOS computer/host name alongside a subtle `This Mac` badge across the Solo card, Map, List, Detail panel, and `New work runs on` selector, while preserving custom display names and `This Mac` routing.
- `+ Link a machine` now discovers online and offline Tailscale peers via bounded, read-only `tailscale status --json`, deduplicates peers already present in `~/.ssh/config`, adds search across SSH aliases and Tailscale peers, and supports an optional SSH username when linking Tailscale peers.
- Map edges and Machine Detail connection views now honestly display `Tailscale` (with latency) when a linked machine resolves to a Tailscale IPv4 CGNAT (`100.64.0.0/10`), Tailscale IPv6 ULA (`fd7a:115c:a1e0::/48`), `*.ts.net` MagicDNS address, or discovered Tailscale peer.
- **Settings > Usage & Machines polish:** Made small Usage labels more legible (at least 11 px), improved Usage filter dropdown border contrast for accessibility, matched Usage chart and provider colours to the muted Settings palette, separated the Machines map quick-link button from the local machine card, and showed clearer errors when renaming a machine fails.
- **Sidebar folding & session/plugin lifecycle:** Keep a newly opened sidebar panel (such as the Terminal side pane) open when switching widgets on narrow windows, cancel queued sends immediately when closing a session, and prevent a plugin run that was still starting from running after the plugin is turned off.
- Hands Mac-app reads and safety classification: batched multi-attribute Accessibility reads, readable snapshots with secure-field stubs and Luhn card redaction, per-caller snapshot LRU isolation, lease-gated read verbs, two-pass scoped context facts, multilingual structural classification eliminating false payment walls, and v3 Step witness hashing covering whole-window recipients and selected rows on outward and destructive commits.
- Dragging a project header in the sidebar now works cleanly past its menu button instead of dropping on hover.
- Reading a project's widget list now surfaces load errors instead of silently treating a failed read as empty.
- Terminal focus requested before a pane opens is preserved at open without stealing focus if you already moved focus elsewhere (including into an embedded frame).
- Account sign-in status re-checks stop promptly once Settings is closed instead of continuing in the background while the start screen stays mounted.
- Updated Simplified and Traditional Chinese Machines view labels for workers to match the rest of the locale glossary.
- Hands: Yes on an action card runs the action at once. The agent no longer has to ask for it a second time.
- Hands: a Mac app belongs to one chat at a time. Another chat is told that the app is in use.
- Hands: a new message to an agent, from you or from another agent, cancels the action it was waiting to do. Esc in the app that an agent is using stops it until you write to it again. A Yes on a new request for one app opens only that app again, and a request from before the stop no longer counts.
- Hands: when you take an app over or remove it from the allowed apps, an action on its way to that app is cancelled in every chat.
- Hands: an agent waits while you use the app yourself, also for an action you said Yes to, and does nothing while the Mac is locked.
- Hands: when it is not clear whether an action reached the app, the agent is told that it may have run, so that it looks before it tries again.
- Hands: an older Nunchiro Hands helper that still runs after an update is replaced before it can act.
- Hands: the agent's cursor shows only when it really acts, and only on the Space you are looking at.
- Hands: a web page title such as "네이버 페이지" is no longer taken for a payment.
- Hands: a card that lets an agent use a Mac app is now approved in the Nunchiro window on this Mac only. You can still say no from anywhere.
- Hands: when you stop Hands (⌃⌥⌘., the menu bar or the Hands panel) it stays stopped, also after Nunchiro or the helper starts again, and Calendar, Notes, Reminders and Shortcuts stop with it. "Resume Hands" in the panel ends the stop. When you end the access of one chat to one app, the panel shows that too, and a Yes on a new request for that app also ends it.
- Typing Korean or Japanese in text fields outside Settings: the Enter or Escape that finishes a syllable no longer sends, saves or closes anything.
- Dialogs keep the Tab key inside them and give focus back when they close; the bot template gallery and the pull request view now close with Escape at once.
- The Digest shows a loading line and a Try again button, and keeps its text readable in a narrow window. The selected template filter and the Board search are easier to read.
- Settings fields no longer save, submit or close Settings while you are still composing a Korean or Japanese syllable.
- Settings shows the scope bar's status pills with their colors, offers Try again when Notes cannot be read, and no longer says there are no widgets while the list is loading.
- Chat typography resets from its section header, and the reset can be undone.
- Onboarding, macOS permissions, In-app browser and other Settings pages have calmer, more consistent details.
- Chat, sidebar and header polish: the header says the state first and names the agent, a PR question keeps its answers in view, and the line above the composer marks who needs you and shows that it opens. A held message shows its reason, its words and Cancel apart; a narrow Side chat or tray no longer cuts its hint, card name or button; a row's menu no longer covers its time.
- Korean headlines in an empty chat break between words, and a long project name breaks after a hyphen or underscore first.
- The start screen and the chat now share one picker: agents on the left, models with search and favorites in the middle, thinking levels on the right, so no level is cut off.
- A chat shows one chip with the model and its thinking level. What you pick there switches once, when the picker closes. ⌘1 to ⌘8 pick a model while it is open.
- Another agent's tab in that picker hands the chat over, which "More models" did before.
- A queued switch reads "→ model · next turn", its cancel button is larger, and it no longer cuts the project name. A disabled model chip still names its model.
- A switch that is on now takes your theme's accent colour in Settings, the Inspector, the permission sheet and the model picker, and the main button in Settings does too. Before, they were black or white in every theme. The knob and the button label stay readable on the accent in light and dark themes.
- Settings > Keyboard > Hints is redesigned. A hint letter is now blue and a kind key is orange everywhere on the page, so the keyboard drawing's dots no longer read as plain black or white. The yellow Shift+key chips are gone from this page.
- A live preview shows the real hint labels in a small mock window. Click it and type a label to open its target, hold Shift with a kind key to keep one kind, press Backspace to step back and Esc to start over.
- The prefix (Ctrl+. or Ctrl+Space, or both) can be chosen next to Show hints and Copy with hints. Kind keys are one short list: Projects and Sessions start a label (p1, s1), and the other kinds use Shift with their key. Click a kind to filter the preview, or click its key to record a new one; two kinds that swap keys say so.
- The keyboard drawing is always open, with an Area filter (Left, Top, Right, Composer) that lights the keys used there, and a Hint alphabet field that checks what you type. A key that starts project or session labels says why it cannot be a hint letter.
- A chat on this Mac can now ask to use a Mac app, with no setting to turn on first. One card shows which app it is, who signed it and whether it holds personal data, and one click allows the app and starts 15 minutes or 40 steps. Every change still asks, and payments stay with you.
- On that card you choose whether the chat may read the text in the window. The choice counts for that chat and that time only, and it starts off when the chat, or a chat that started it, has read the web or your mail, or when Nunchiro cannot see what its agent reads. Without it the chat gets the names of buttons and fields only: no window titles and no pictures.
- Only the window on the Mac that runs the app can allow it. Another device says "Answer on" with the Mac's name and can only refuse.
- A bot still needs its own permission to use Mac apps, and it needs the private setting for Mail, Messages, Notes, Calendar, Reminders, Contacts and Photos. A plain chat and a private bot cannot use a web browser through Mac app control.
- `nunchiro hands` lets an agent work in an allowed Mac app: `apps`, `use`, `windows`, `snapshot`, `press`, `set`, `select`, `menu`, `scroll`, `leases` and `done`. It has no command for screenshots. `nunchiro skill get nunchiro --file hands.md` explains it.
- When an agent that your chat started waits for a Mac app, the chat shows one line with an Open button that takes you to its card.
- Settings > Permissions & Approvals lists the Mac apps you allowed, each with Remove. Settings > macOS permissions shows Accessibility, the only macOS permission Mac app control needs.
- Hands: when an agent needs you to sign in to a Mac app, type a code or solve a check, it asks with a card. The card shows the app, who signed it and the address that Nunchiro itself read, with the site's own name in bold, and warns about look-alike letters, pages without encryption, a form from another address and an address that changes while you type. What the agent says stands apart.
- Hands: "I'll do it" gives you the app and "Done, go on" gives it back. While you have it, no agent can read it, take a picture of it or act in it. Only the Nunchiro window on that Mac can do this; other devices say where to answer.
- Hands: after a sign-in by hand, the text and the picture of the app stay hidden from agents until the form is gone or the app quits, also after Nunchiro starts again. "Clear sign-in lock" in the Hands panel ends it at once. A browser, or a window with tabs, stays hidden until it quits or you clear the lock, because a form can be in a tab that does not show.
- Browser: while you have control of an agent's page, a line under the toolbar shows the site you are on and the same warnings.
- The Bots group in the sidebar has its own New bot and Open Bots buttons, and each bot there shows its face. With no bot yet, Set up opens New bot with the office notes chosen.
- You can give your main bot your own role title in place of Chief, when you first name it or later on its Bot page.
- View options and All machines are no longer cut off beside a narrow sidebar.
- You can open the Digest again after Mark read: from the command palette, from Settings > Notifications or from Bots.
- Searching Settings for "bots" offers Open Bots. A schedule on a bot's page opens that schedule.
- Worker models are set in one place, Bots under Models and limits, and no longer also in Settings > Team.
- The status bar's usage shows two thin rows per provider: the 5-hour and weekly windows, or a Claude model window such
  as Fable, with one shared reset time when both reset together. Codex reset tickets show as a small "↺1" chip.
- Antigravity's limits are now in the status bar and its popover. Both groups show side by side; a used-up group shrinks
  to one chip. With more than two groups, the bar shows the two most used and counts the rest. The bar shows the last
  reading Nunchiro kept; Refresh asks `agy` for a new one, and keeps the old one if that fails.
- An old reading is dimmed on the bar instead of printing "as of" there; the popover says when it was made and lists
  every window.
- The Usage page no longer counts an Antigravity window whose reset has passed, and a reading from an earlier day shows
  its date.
- Hands: save a password or a one-time code key for one Mac app, or use it once. You type it into a small window of Nunchiro Hands, opened with the lock button in the message box. It stays in your login keychain behind Touch ID and never reaches an agent, a chat or a log.
- Hands: when an agent needs to sign in to a Mac app, it can ask you to fill a field. The card shows the app and the address that Nunchiro read, and you pick the sign-in. One click also covers the code of the same sign-in for two minutes. After that the app is hidden from agents, so you press the sign-in button. Browsers, pages without encryption and web pages inside apps that are not built with Electron stay a sign-in by hand.
- Hands: one-time codes (SHA-1, SHA-256 and SHA-512, 6 or 8 digits). A code field that shows its text gets a code only when you click "Put the code here". While you sign in by hand, "Show my code" opens a window with the code; a copied code leaves the clipboard after 30 seconds.
- Hands: while an agent waits for you to sign in, a password or a code that you paste into the message box is held back, and Nunchiro shows the lock button instead.
- Settings > Permissions & Approvals > Mac apps lists your saved sign-ins and can delete one or all of them.
- Add 1-click diagnostics in **Settings > About** and the `Cmd+K` command palette (**Copy diagnostics** for a closed-schema summary with versions, counts, and passive status — no prompts, tokens, or file paths — and **Save diagnostics bundle** with **Show in Finder**), backed by a new passive read-only `nunchiro diagnose --summary` CLI flag.
- A chat with two or more of your messages shows a small tick for each one in its left margin. Point at a tick to preview the message and its reply, click it to jump there, or use the arrows above and below to go to the previous or next one.
- The `/` menu lists each agent's built-in commands next to your project and personal commands and skills. Typing `/usage` or `/config` opens Nunchiro's own view, unless you have your own command or skill with that name, which still goes to the agent.
- Before your first message in a chat, you can pick another agent or model and the chat starts again with it, keeping your draft and images. If the new start could have looser permissions than the current one, Nunchiro hands the chat over instead.
- `/model` and `/effort` in the composer now open the model and effort picker instead of the agent's terminal picker. A session without that picker, or a project or personal command or skill with the same name, sends the command to the agent as before.
- Usage: an opt-in switch in Settings > Usage, "Ask Anthropic for Claude usage". When it is on, Refresh (in the status bar's usage popover or on the Usage page) reads your Claude sign-in on this Mac and asks Anthropic once for your 5-hour, weekly and per-model weekly limits, such as "Fable (7d)". Nothing is stored except the numbers. It is off by default, and nothing is asked without a Refresh press. If the read fails, the model lines are hidden and the popover says why.
- The context ring beside Send no longer stays missing for half a minute when the window is busy as it opens.
- A schedule that holds itself now says so. When Nunchiro did not see how its last run ended, for example after a crash, the schedule reads "held" instead of "running now", and its detail says why and what ends the hold.
- When a crash or a timeout cuts an approved action in the middle (a calendar event, a reminder, a shortcut), Needs you now asks "Did this happen?". "It happened" or "It did not" settles it, and the same target can be used again.
- Settings > Machines no longer shows Start pacing, because it changed nothing. A saved value stays in your settings file.
- Bot details now include a local Skills section to attach skills from local Claude, Agents, Codex, or Nunchiro folders to a single bot, with a reversible move-from-global backup and one-click global restore.
- Added 20 built-in bot templates to the gallery (10 automation bots and 10 specialist personas) along with a `Specialists` filter in the Templates view, and expanded `receipts-clerk` to track recurring bills and due dates alongside receipts.
- Installing built-in daily templates such as `evening-chief` and `open-loops` now automatically configures their built-in brief data (with full rollback on failure) so scheduled runs receive pre-fetched digests and open loops without needing Home-lead privileges.
- Note on downgrade: pending specialist install cards saved in `queue.json` use the new `specialist` template group and cannot be loaded by older core versions until approved or dismissed.
- After messages, another agent's tab in the model picker lists that agent's own models and thinking levels; picking one hands the chat over to that agent on that model. Nunchiro refuses a model or level the agent does not offer instead of quietly starting on its default. When an ACP agent cannot be set to the picked model, level or your permission mode, the hand-off message is not sent: the chat says why and keeps the message, and Cancel send puts it back in the box. A chat whose ACP agent says it runs in a looser permission mode than the one you picked takes no messages until you pick a mode; a mode change you allow when the agent asks for it (as when it leaves a plan) counts as your pick. A hand-off that picks a model is refused while the target's model is being switched.
- Fixed web UI reliability across Chromium and WebKit: the model picker stays stable when a transcript message arrives while open, Create PR / Commit / PR view forms retry busy core refusals, Settings redirects reliably scroll to the moved section, Worktree Tidy pauses background gone-record cleanup during bulk removal, and the status-bar usage button meets the 24x24 minimum hit target before accounts load.
- Mac apps: a stop now holds for work that was already waiting. After you revoke an app, after its time is over, or after Nunchiro Hands restarts, a bot's waiting read or action no longer reaches the app, and a list of apps no longer names an app that was just revoked.
- Mac apps: when a stop cannot be saved to disk, Nunchiro now tells you "not saved" instead of reporting success, and nothing of Nunchiro Hands runs until the stop is saved or you press Resume Hands.
- Mac apps: after you stop Nunchiro Hands, no Calendar, Reminders or Shortcuts change can start in the moment before it quits.
- Settings > Permissions > Mac apps now lets you choose how much an agent may do in each Mac app (Careful, Smooth or Trusted app), let a bot start there without a card, and remember buttons you said yes to. The choices are sealed with a key in the Keychain, so a hand-edited file falls back to Careful. The menu bar shows which bot works in which app, the Digest gets one line per run, and Pause everything stops Mac apps first.
- Mac apps: a bot that starts on its own has one budget of time and actions for each app in a run. When the budget is used up, its waiting actions do not run, and Esc or Pause does not give the budget back. Pause and Esc end Nunchiro Hands at once, and the Digest counts only actions that reached the app.
- Hands can run small groups of safe steps, point to a safe control, and show the control behind a Mac app card. Payment previews show only a grey ring.
- Pressing Esc during a card preview dismisses the ring and leaves the chat running. You can show the ring again after it fades.
- The Board no longer shows a task under Done when its agent stopped without a result, reported a failure or a block, or was asked for changes. The card waits under Next and says why.
- A task's receipt on the Board now says whether Nunchiro verified it or it was only claimed.
- Settings > About > Updates now recognizes signed GitHub Releases builds without showing "Off: no update folder is set." or the local-folder input when no local override is configured, and "Check now" shows live checking feedback before reporting whether the app is up to date.
- Diagnostics summary and bundle exports launched from the macOS app now resolve CLI tools using the user's login shell `PATH` so installed `claude` and `codex` binaries are detected, and report passive Full Disk Access status consistently with Settings > macOS permissions.
- Narrow segmented controls in the Schedules form and Team level picker now expand vertically so wrapped or stacked options are never clipped.
- The Context widget and Inspector now display percentages that match the shown `used / window` token ratio while preserving warning colors near auto-compact limits.
- Project-scoped non-lead bots now show their portrait in the sidebar without taking on lead styling.
- Chief role title selection is now surfaced during Chief setup and in Settings > Permissions & Approvals, with a clear rename affordance on the role title chip.
- Keep the Reach control visible in Permissions & Approvals when `life.reach` is on so you can toggle it back off without editing settings files.
- Support `--no-mcp` on `nunchiro session start` and `nunchiro agent start`, and list offending private connector or server names in browser reach refusals.
- Add an explicit Private Reach opt-in toggle in Bot Details (off by default) and an actionable recovery hint when Layer 1 `nunchiro life` bridges refuse a seat without private Reach.
- Hand browser control back to the agent when closing a browser payment hand-off card, and prevent Take over from broadcasting control or maximising when no browser page is open.
- Exit non-zero with provider-specific install and PATH recovery guidance when starting a session for an uninstalled agent CLI.
- Cmd+W closes the split you are in before it closes the tab, and closing a split with an agent in it only hides the agent: it keeps running, and only shells end.
- Cmd+Z runs the Undo offer on screen, such as bringing back a closed tab, also from an empty message box and from Edit > Undo. With no offer, or in a box with words, it undoes your typing as before.
- A message you started in a split is still there when you open that split again.
- Diff shows added and removed lines in clearly visible green and red in Warm Charcoal, Stone Light and other muted themes.
- Diff opens wider on large windows, its buttons and the Files buttons wrap instead of being cut off in a narrow panel, and it opens on your first tracked change and leaves out Nunchiro's own untracked playbook file.
- Esc over the board's Columns dialog or a theme's `…` menu closes only that, and the theme menu opens downward when there is no room above it.
- Tasks with the same title keep separate prerequisites and acceptance criteria. Overlong titles and criteria now show an error.
- Merge requests stay available until work lands. A session leading the project receives goals and merge decisions, and removing a merged worktree releases waiting tasks.
- Handing a task to a new writer stops the idle writer first and keeps its permission limits. Close warnings identify the current writer.
- The sidebar now lists a project's Lead and bots, its worktrees and its notes. Ordinary sessions of the main folder are in the tab bar only, and the bars on the project's header still count them, so one click reaches a session that works, waits or failed.
- Names under a project now start in line with the project's name.
- Each session tab shows its agent's icon beside the status dot (a terminal icon for a shell). Tabs keep a readable width, and the tab bar scrolls when they do not fit. When another session's message waits for a gap in it, the tab shows that sender's face.
- The chat no longer keeps an empty Needs you row above the message box. The open session's question still shows there, and Decisions lists them all. To get the row back, add **Needs you** from the Library.
- A project's right-click menu now lists only actions for that project.
- The green count on a project's header now says "done", and a finished session that can start again reads "resumable" everywhere.
- Settings search now finds the Mac apps, reach and macOS permission settings by words such as "Hands", "Reach" and "Accessibility".
- A session that leads a project can now be told to stop: "Stop leading" is in its menu and the tree row menu.
- Ticking "Leads this place" on a bot no longer pins it to the top model, and a later chat with a bot no longer makes its finished or paused schedule look like it is running.
- History: "Continue" on a Claude chat that never got a reply starts fresh instead of failing, the whole row opens the conversation, and the tab you are reading stays open.
- Search lists sessions it could not search in a closed fold, apart from the matches.
- "Review in Decisions" opens Decisions; a template card is named for the bot, and a double-click on "Open" no longer answers it.
- "Mark read" clears the Digest's "new" count at once, and "Edit" under a bot's Mac apps opens on that bot.
- Antigravity quota now reads as percent used, a spotlit provider's chart line shows its own values, and "One theme" keeps the theme on screen.
- Quick setup starts at Manual approvals instead of Full access, and says which worktrees its auto-clean removes.
- The Room explains why you cannot type and offers to start or continue an agent; the Watch board no longer offers column moves that do nothing.
- Added full chat view support for `codex-cli 0.178.0`, and kept user prompts and replies visible in chat for untested versions when Stop hooks do not report them.
- Fixed switching a fresh Claude session to Codex so it starts in the matching or stricter permission mode while preserving Nunchiro hooks and permission ceilings.
- The command-line tool is about 20 MB smaller because it no longer bundles or serves the browser interface. The desktop app still includes its own interface.
- **Board:** cards, watch cards, the list and the card detail now show each agent's logo, and working, needs you, failed, done and idle use the same still marks as the sidebar rows.
- **Board:** a card's detail now opens as a short briefing: one line with the agent, state, project and time, then the outcome and its proof, then what was done as paragraphs, lists and code. The agent's name and full paths fold under Runtime details.
- **Board:** titles on watch cards now line up with the rest of the card.
- Settings > Providers now lists a short set of agents: Antigravity, Cursor, Hermes, Grok and OpenRouter. Any other ACP agent is added with Custom command, and agents you already added stay as they are.
- In the agent catalogue, an agent already on your Mac now says "Set up" instead of "Install", and the OpenRouter form says that it runs through OpenCode.
- The selected Settings page, the selected provider and the "New version" badge now take your theme's accent colour, and provider marks keep the same colour in Settings as in the tree and the tabs.
- Cancelling the folder picker of Add project no longer leaves an empty popover open.
- Edit > Find in Files now always searches files, and an old "Search sessions" no longer comes back when you reopen Search.
- The command palette gains "Open the Room" in a project without a lead and "Switch between light and dark", and no longer lists itself.
- Team and Schedules now open on the side of their icon, and the icon of a panel folded away in a narrow window is no longer drawn as open.
- Added a read-through multi-file skill library that discovers project-local, Nunchiro vault, and user skills (`.agents`, `.claude`, `.codex`, `.gemini`) without modifying existing files, per-seat skill selection and runtime projection for Claude Code, Codex CLI, Antigravity, and generic ACP agents, and `nunchiro skill list`, `find`, and `get` CLI commands.
- Removed obsolete development scripts, archived design mockups, legacy v1 chat cache migration shim (preserving v2-only validation), unused generated TypeScript wire stubs, and unused internal web exports.
- Chat recognizes Vim prompts and custom status lines, hides internal skill instructions and agent hand-backs, and shows when subagents finish.
- Queued messages wait for leftover text to clear after a missed Enter. The composer explains when a terminal draft is holding a message.
- Skill turns stay active through compaction. The permission menu leaves every mode unchecked when the current mode is unknown.
- Support open role attributes (review verdict, coordinating, ACP agent, routing rule, default level, tags, and up to 200 roles) with removable `Lead` and `Scout` presets, attribute-keyed review checks, and ACP level lookup by agent name.
- Projects can run more workers as machine capacity allows. Leads can preview and start dependent tasks from a plan, and workers can claim ready items for two minutes.
- You can restart your own tabs and open teammates at the worker limit. Starting a tab resumes paused staffing even in a project with no open tasks.
- Add native OpenRouter support with one-click OAuth PKCE sign-in, Keychain key storage, live credits and key-limit checks, isolated Claude Code, Codex, and Hermes harnesses, and pre-authorized overflow spend caps.
- Usage: an Antigravity quota bucket that is turned off now shows as unavailable, not as 100% left. This update also lays the groundwork for matching each role to an agent, a model, an account and a Mac by one set of rules.
- The default Reviewer can use Codex to review Claude work even when the place has a Claude account selected.
- Owners can move a session to a metered or unprobed account by naming it in `agent failover --account`. Automatic moves still require a verified plan enabled for Auto.
- Task staffing respects inherited access and recovers interrupted starts. Explicit ACP reviews and account moves work again, and failover checks the replacement before stopping the current seat.
- Task staffing and reviews can choose among verified subscription accounts. Use `nunchiro lead explain --role Builder --task ID` to preview the choice and see why other accounts were skipped. Tasks retain writer history across replacements and can wait for quota to return.
- Workers can no longer borrow a bot’s role when it has Hands access or a named browser profile. Transferring a bot clears delegation approval.
- ACP workers receive their role notes and skill catalog once. Antigravity reports partial scoping when it cannot mount skills.
- Codex workers can start offline with recently refreshed credentials. A refused model switch leaves the running worker’s skills intact.
- Workers can use pinned skill bundles, request named Claude MCP servers, and wear an approved project bot's role without taking over its chat. Delegated workers can propose memory lessons for review.
- Teams can use OpenRouter on this Mac after eligible plans run out. Overflow requires explicit consent, fresh verified credits and both a per-run reservation and a daily budget.
- Board reviews now track edits in subfolders, keep unreviewed commits visible, and deliver reviewer briefs after account changes with auto-advance off. Checking a merge skips configured merge drivers.
- Review briefs now work with auto-advance off. The board keeps dependencies and review status accurate as tasks move and reviewed changes land.
- The Board groups related tasks and shows routing, review status and who reported each outcome. You can return from a session to its card, continue work on another account and pin a reviewer for a project.
- New projects use Auto review. Reviewers must receive the brief for the revision they approve. Agent closes now check outstanding work by default, including protected changes in the project checkout. A missing prerequisite keeps its dependents waiting.
- Imported skills now reject commands and hooks. Their read-only limits follow side chats and account changes, and Claude can resume with the same isolated history.
- Review imported skills and their SHA-256 fingerprints in Decisions before installing them. Settings now shows the Skill Library, staffing presets and a preview of Lead’s choice. Bots can be approved for project reviews, and proposed staffing changes require owner confirmation.
- Imported skills now run read-only with web and outbound tools disabled. OpenRouter staffing limits and harness choices save together.
- Continuing a Claude session on another account keeps the same conversation, including when Nunchiro has to reopen it on the original account.
- Opening Providers avoids duplicate sign-in checks. In Approvals, a checkmark identifies the current role title.
- Use the arrow keys to move between Profile and Memory on a bot’s page. A finished bot tab stays readable until you switch away to another tab.
- Team settings open with the project's review controls first. Account labels use your language, and skill folders show shorter names with the full path available on hover or right-click.
- Remote sessions stay visible in the sidebar when a local worktree has the same path.

## 0.1.101

- The Files sidebar and file tabs now work for a session on another Mac reached over SSH. Its files are read on that
  Mac and are read-only here; an HTML file shows its source. Search and Go to file say they do not reach another Mac
  yet.
- A branch name in Korean (or another script) is shown whole on a Mac whose git is older than 2.40, as the one that
  comes with Xcode 14 to 16: the worktree row, the pull request chip and the review prompt showed it cut inside a
  character.
- Nunchiro's memory grows less over a long session: the terminal output it keeps for each session (the last 1 MiB)
  now takes at most that much memory in each of the two processes that hold it, where it took up to twice that.
- Nunchiro does less work on every turn of a long session: it no longer copies each session's list of sent messages
  on every look and every save.
- A Claude session that Claude Code compacts while it waits at its prompt no longer shows as working until its next
  message.
- The new trigger form shows each caption in full ("Pull requests", "Project folder", "Before it starts") instead of
  cutting it short. The Digest says "1 line" for one line. Night tidy's card stays readable in the narrow sidebar,
  and a board question's full text opens in the middle of the window, not in its top-left corner. History's counts, days and run lengths and a queued message's time are readable (they were
  under 4.5:1).
- A new trigger's form keeps each field's note under the field instead of squeezing it into the label column, and a
  bot's Memory tab draws its Night tidy choice (Follow, On, Off) as the same switch row as the rest of Settings. History's empty hint is readable (it was under 4.5:1).
- Nunchiro does less work while sessions are idle: it no longer re-reads an idle session's sub-agents every 5 seconds.
- Agents in a Nunchiro session load the artifacts skill again before they write a report or diagram, so the file
  shows in the chat instead of a scratch folder. The nunchiro skill now names the plain shell worker
  (`agent start --kind shell`).
- Tab now reaches a closed fold at the end of Bots, Settings or the Board (such as "Models and limits" and "Memory"). A bot
  removed while its page is open returns you to the list's first bot, and a chat that opens while you are in the Team
  view's tabs no longer takes your place there.
- In the Bots view, keyboard users keep their place: opening a bot moves to its name, saving or cancelling its SOUL returns to Edit,
  and Back returns to that bot's row. Opening the Team view again keeps focus on its selected tab.
- A question from an agent no longer shows as two cards.
- Settings > Providers always shows an Antigravity card, right after Claude and Codex. Its Google sign-in gives a
  link that Nunchiro checks first, with Open in browser and Copy link. If you finish the sign-in on another device,
  paste the address its browser ended on into the card to complete it.
- A window's terminal no longer passes its own automatic answers (colours,
  device reports, focus) to an agent while a dialog shows or waits as a card.
  Typed into a dialog, the characters of such an answer could be read as keys.
  A Codex that starts with a window open may get no colour answer and then
  uses its default colours.
- A Reviewer from another model family no longer stops a task on that agent's question about the folder. Where
  the other agent is signed in but has not been trusted in the project yet, a fresh session of the writer's own
  family reviews instead, and the project's room says so once, with the way to trust the other agent there.
- The Antigravity card in Settings > Providers can now install the pinned Antigravity runtime for your Mac with live
  progress and cancel, then take you straight to approving it. After you sign in, Antigravity's available models and
  thinking levels appear on the card right away before your first session.
- The Digest names each task whose Reviewer ran on the writer's own model family because the other agent has not
  been trusted in the project yet.
- The Assistant can now write a file you name that is not there yet (for example "write the result to
  ~/work/plan/proposal.txt"): the access line for that file holds at once, without `/add-dir`, and nothing else in
  the file's folder is opened. The same holds for a folder you name that is still to be made.
- The Assistant's check for new room messages now runs without a question.
- A recursive listing (`ls -R`) of folders you gave the Assistant now runs without a question. It still asks with
  `-a`, with a path outside those folders, or when it would list a folder whose access you removed.
- The window does less work when one session is busy and many others are listed: a session that prints no longer
  makes the window draw itself twice for every change, and a long list of ended sessions costs less on each change.
- A worker's REPORT.md now counts as done when its status line sits under a heading, is in capitals or in bold, so
  the review starts. A report with no status line tells the lead at once what was expected and what was found, and a
  worker's brief now names the exact first line to write.
- The answer strip no longer shows a waiting permission as "answered in the terminal or gone" while
  the pointer rests on it: when Claude's prompt is filed again under its hook, the line follows it.
- A session whose agent process is stopped now shows "stuck" instead of idle. A message you send to it waits and says
  it was not delivered, and goes once the agent runs again. New conversation on a stuck Lead offers to close it and
  open a new one at once, instead of after the five-minute wait.
- Each paired machine now has an access level (Approval required, Auto-accept edits, Auto or Full access): the highest permission a session you start there may run with. Every existing machine starts at Approval required, so sessions there ask before edits and commands until you raise it in Settings > Machines.
- Starting a session on another machine now needs the same Nunchiro version there; an older one refuses the start and says to update.
- Pairing a machine is now four steps (Address, Verify, Access, Project folders), each machine's project folders can be edited in the window, New session has a Run on choice, and Settings > Sharing & access lists each machine's access.
- For a session on another Mac reached over SSH, Go to file (⌘P) and Search now find files on that Mac, and you can
  edit and save its project files in the file viewer. Saves stay inside the session's folder there; Nunchiro's own
  data and settings files cannot be changed from another machine.
- The "Rules file changed" card keeps its Apply button off until you press "Show all" when a long change does not
  fit (the button says "Read all the changes first"). A rules file with hidden characters in its judge or in a review
  path is not offered for Apply, and a bot's offer of a new bot with hidden characters is refused.
- The answer strip no longer approves what must be read on its card. For a rules file, a new bot, an Outbox send, a
  goal, a trigger, a roadmap or a design question it shows "Answer it on its card in Decisions" with only the card's
  no ("Not now", "Keep my rules", "Discard"), and the Y key does nothing there.
- A schedule card that cuts a long task keeps its Add button off until you press "Show all" (the button says "Read the
  whole task first"). When an agent proposes a goal, an open loop, a lesson, a roadmap or a design question with
  hidden characters, Nunchiro refuses it and tells the agent why.
- "Into main: ask me" off now needs a test command: a project with no judge (no Cargo or package.json test, and none
  you set) keeps your merge card, and the card says so and where to set one. Before, such a project's reviewed work
  merged with no test run at all.
- "Into main: ask me" off works for a project whose only remote is a folder on this Mac: reviewed work that passed
  your judge merges locally and is not pushed. Before, the lead was told to open a pull request that no host could
  take.
- The project's own test command (the default judge) is read from the Cargo.toml or package.json committed on the
  default branch. A file that is only in the working folder, or only on a task's branch, no longer counts.
- A project that had a remote on a host keeps your merge card when that remote is later removed or turned into a
  folder: the rule alone no longer merges it locally.
- The judge of a no-card merge runs on exactly the commit the review named, and "Judge passed" is noted only once the
  merge is cleared.
- Changing or clearing the judge takes back a merge that the old judge had cleared and that has not happened yet.
- A command sent while the core stops no longer fails with "Invalid argument (os error 22)" on a busy Mac: it reads
  the core's answer and runs again on the next core.
- An empty Home project list now says where a project is added, and a bot with no topic file says when one is written.
- A first message to a Codex seat no longer goes in before Codex's own folder
  question. When Codex's config does not list the seat's folder as trusted,
  the message waits until the start is over: the agent's first turn began,
  or 20 seconds passed with no question on the screen. A seat in a folder
  that Codex already trusts takes its first message at once, as before.
- While such a message waits, the chat says "Waiting for the agent to finish
  starting" (English only for now).
- In that time a window's terminal also keeps back its automatic answers
  (colours, device reports), so such a Codex start shows Codex's default
  colours.
- An idle Nunchiro uses less CPU: a session that only redraws its status line no longer keeps the core busy, and the
  background checks for triggers and board sources sleep while there is nothing for them to read.
- Nunchiro adds less to each agent's context: under 4 KB for a new session and for a team lead, before the lead's own job, memory and rules. The longer instructions are read when a task needs them (`nunchiro skill get team`).
- A working agent no longer shows "needs you" because of text it only displays: a file in Claude Code's side pane, a
  diff, command output or a quoted prompt that reads like a permission question. A question is read only where the
  agent draws its own.
- Providers rows in Settings > Providers can be reached with the keyboard and chosen with Space or Enter. VoiceOver can
  now press the key slots on Settings > Keyboard.
- The Context widget's card in Layout's widget library now shows its description in your language, not in English.
- In the narrow Schedules sidebar, a long "Add trigger" button (for example in French) moves under the Triggers title, so the sidebar no longer scrolls sideways.
- Settings: the New version menu of an agent near the bottom of the page now scrolls into view when you open it.
- What you type right after opening the command palette for the first time stays in the palette. It could be lost, or go
  to the terminal or message box you came from.
- After a commit from the Diff panel is refused, Esc closes the form in the Mac app too.
- Worktrees and the daily Digest no longer fail to load when many requests meet at once as the window opens.
- In the Diff panel, the file you scroll to or choose loads before files that are off screen.
- A message you send right after you stop Claude now keeps running: the earlier Stop no longer ends the new turn.
- Settings: choosing the section you are already in now returns to its top.
- Settings: in a small window, the terminal font list now scrolls into view instead of running past the window's edge.
- Settings > Providers and the first-run steps: provider names are easier to click.
- Schedules: a scheduled run whose turn finishes quickly now updates its status to finished instead of staying marked as running.
- You now name a project's default branch with `nunchiro task default-branch <name> --project DIR`. Until you do,
  every branch there follows "Into main: ask me", so reviewed work no longer merges into any branch as if it were a
  lead's working branch: before, a default branch not named main or master got such work with no card and no test.
  Nothing an agent can write in the repository (`origin/HEAD`, git config, a tag, a branch switch) changes the branch
  you named.
- A goal run no longer takes work that your rules let into a working branch for reviewed work on main: a merge
  cleared with no card counts only on the branch it was cleared for. Your own yes on a merge card counts everywhere,
  as before.
- Settings adds a project scope bar across Providers, Team, and Projects with per-project override tags and one-click reset.
- Reporting (Card vs Digest) now lives under Agents > Team with collapsible always-a-card and lead-rule groups, searchable fields, and read-error retry.
- Onboarding shows a live step progress pill in the Settings rail without marking unvisited pages as seen, and moves to System once complete.
- Keyboard search toolbar stays pinned while scrolling with live match counts, About adds a local "Copy diagnostic command" button and licence retry, and macOS Permissions, Sharing & access, Artifact libraries, Environments, Browser, and Appearance gain cleaner layout and error handling.
- Removed the percentage-based Run budget and Day budget caps from Team settings, goal runs, and Decision cards;
  Turn budget, Context handover, and Codex weekly reset keep working unchanged.
- Existing project playbooks that still set those caps load cleanly and drop the retired entries on next save;
  pending budget cards from before the upgrade are retired into a single Digest note, and `nunchiro task run-budget`
  and `day-budget` exit 0 with a deprecation note for one release. Going back to 0.1.0 brings the default budget
  caps back.
- An idle Nunchiro uses even less CPU: sessions waiting on a settled card and read-only status polls no longer keep the
  core awake at its fast tick rate, delivery and board checks skip empty work while idle, and the window loop backs off
  smoothly without delaying held questions or pending timers.
- Cards and status changes from another Mac over SSH wake open windows right away instead of waiting for the next idle
  refresh tick.
- A Nunchiro window left in front uses much less CPU while nobody types: after 10 seconds without input, the blinking
  text cursor in the message box or settings search rests (macOS redrew the window for every step of its fade). The
  field keeps its focus and its text; the next key, click, scroll or mouse move brings the cursor back, and that key is
  typed as usual, Korean input included.
- The menu bar count and the Dock badge now follow the open window's own updates instead of asking the core every
  second, so they change sooner and an idle Nunchiro wakes less.
- Settings now uses a six-group left rail (General, Interface, Agents, Code, Connections, System) with a compact top
  bar, live search, and single-click navigation instead of folded sections. History moved into the Terminal page, and
  existing History keyboard shortcuts carry over automatically.
- The Usage page has been rebuilt, and Settings > Providers now splits into a provider list and detail pane with
  default agent, model, and thinking-level selection for new sessions.
- Note: version 0.1.1 was never published; its six changes are included below for people updating from 0.1.0.
- Home has a daily Digest: one page, built from Nunchiro's own records, that you read once a day. Merges your rules
  allowed, reviews, scheduled runs and your assistant's latest words are lines there. Cards stay only for what cannot
  be undone, goes outside, or changes what you allowed.
- A long message typed to an agent that reads slowly now arrives in full.
- A folder that holds a command able to send mail or messages can no longer be added to what a session may use
  without asking.
- A command sent while the background service restarts runs on the new service instead of being lost.
- A webhook request that a trigger refuses now gets its whole answer.
- New text in this version is in English only. The other languages follow before the public release.

## 0.1.0

The first pre-release of Nunchiro, a Mac app for working with coding agents. Expect breaking changes between versions.

- Runs your own Claude Code and Codex in real terminals, and shows each session as a terminal, a chat, its files and
  its diff in one window. Nunchiro uses your own installs and sign-ins; it does not call a model itself.
- Every permission request and question from every agent lands in one queue, so nothing waiting on you gets buried.
- Images, HTML and Markdown an agent writes open as cards in the chat.
- Bots with a face, a SOUL file and a seat: a project lead can take work, hand it to other bots and bring back the
  result as a pull request.
- Signed and notarized by Apple, as a DMG to drag into Applications. The installed app updates itself from the next
  release.
- Needs macOS on Apple silicon and Claude Code or Codex, installed and signed in by you.

## 2026-11-28

- A project lead now merges a bot's task work into its own working branch by itself once the work is reviewed and
  approved, so you no longer press a merge card for each task; you get the lead's final result as a pull request.
  It never merges into the main branch: while the project is on its default branch, the card still asks you. Settings
  > Team has "Ask me before merging task work" (off by default) to bring the card back for a project.
- Settings > Assistants has an Account connectors switch. Off, your assistant starts with no tool server at all, so
  your claude.ai connectors (mail, calendar and the rest) never reach it, and any tool from one is refused if it shows
  up anyway. It still works with files in its folders. It applies the next time the assistant's seat starts.

## 2026-11-26

- A new bot takes a name and one sentence: "New bot" in the Bots view, or "New bot…" in the command palette. Its face
  is given and a press changes it, and six starts (Lead, Reviewer, Release notes, Chief, Peer watch, Docs) fill the
  sentence. Its chat opens at once: the bot greets you with one question, does one small job and writes its own SOUL
  file, which the chat shows on a card with Read, Edit and Undo. A Lead or Chief start asks in the chat where the
  bot sits; nobody takes a seat before you say so.
- A bot can offer you a new bot when the same kind of work keeps coming back. You get a card in Decisions with the
  name, the job and what the bot counted; nothing is made before you press Create bot.
- "Hand to a bot…" in a worktree row's menu hands that worktree to a bot you pick, with a line on what to do with it.
  The bot's chat opens; with no line, the bot asks.
- Bots have their own view ("Open Bots" in the command palette, also reached from Settings). Every bot has a face
  that shows its state (resting, working, needs you), a seat (Chief for the office, Lead of one project, or none), a
  SOUL file that says who it is and that you can edit there, its schedules, and its model settings. A project lead's
  chat header shows the lead's face.
- The teammates you already have become bots as they are. Your team file is copied to a backup before the first
  change, and an older build still reads it.
- An outward action is refused, not asked, when its card could not show all of it: a command too long for the card,
  or a call that carries a field named like a secret (a token or a password). This holds for Claude, Codex and ACP
  agents. The card for an ACP agent's command also shows its folder and the variables the agent set.
- Fixed: installing an update could put the old build back with "sessions did not come back" when an agent's own
  `nunchiro` command started the background service in the middle of the install.
- Showing a chat puts the cursor in its message box, and so does coming back to the window. A button, card, menu,
  dialog or field you had focused keeps the focus.
- Fixed: the window could crash when an agent's list of subagents came back in an unexpected form.
- For contributors: every web test, the screenshot tests included, and the long Rust tests run once a week on
  hosted CI; pull requests keep running the core set.
- Codex sessions and ACP agents now ask before an outward action too, as Claude sessions do: publishing a package,
  creating a release, making a repository public, or sending mail or posts through an MCP tool. In Codex the action
  waits for a card in Nunchiro, also in full access, and runs only when you allow it. For ACP agents this covers
  commands the agent asks Nunchiro to run; a tool an agent runs inside itself is outside Nunchiro's reach.
- A Codex start whose extra arguments set hooks is refused; keep your own hooks in Codex's config file.
- Fixed: on a second Mac driven over SSH, agents said "Not logged in" (and `gh` that its token was invalid) when
  Nunchiro's background service had been started by the SSH connection. It is now started in that Mac's login
  session. When nobody is logged in there, the Machines page says that its agents may not be signed in and what to do.
- A message you send to a session that waits at a start question (such as Claude's folder trust) is no
  longer refused: it waits in that session's queue and goes in once you answer the question in its terminal. From
  the command line, `nunchiro agent prompt` now says which session waits at which question, on which Mac, and how to
  drop the message, instead of only `agent_blocked`.

## 2026-11-25

- Every standing seat (a project's Lead, an assistant, a teammate) has a "New conversation" button in its header.
  One press stops a running turn and opens a fresh conversation with the same role, folder, model, effort and mode.
  The old conversation stays in History, and Undo (10 seconds) brings it back. Agents that cannot continue an old
  conversation show the button as unavailable and say why.
- Paste a `claude mcp add NAME -- COMMAND` line into the chat box and Nunchiro offers to add that MCP server. Nothing is
  added before you click; an idle session restarts with the server, a busy one gets it at its next restart, and values
  passed with `-e` are never saved.
- On a Mac where Claude and Codex have never run, the first prompt in Quick setup starts in Assistants, with no folder
  to choose first.
- Every Claude session asks before an outward action: publishing a package, creating a release, making a repository
  public, or sending mail or posts through an MCP tool. A project's own settings cannot turn this off.
- The status bar account applies to every new session. A card shows when the checked account has used a set share of
  its week (98% by default; you can change it). Nothing switches accounts on its own.
- Installing an update waits until the running agents are idle, with a time limit, instead of replacing the core
  under them.
- `nunchiro events --history DAYS` reads a small journal of state changes that survives a restart of the background
  service.
- The background service writes far less to disk while agents work, and builds from source use less memory.
