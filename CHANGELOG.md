# Changelog

What changed for people who use Nunchiro. Newest first. Nunchiro is in development; expect breaking changes.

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
