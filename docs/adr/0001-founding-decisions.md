# ADR 0001: Founding Decisions

- **Status:** Accepted (founding record, amended through 2026-11)

## Context

Nunchiro is a lightweight macOS desktop workspace for running coding agents in parallel, inspecting what they produce (diffs, files, HTML/Markdown artifacts, browser panes) in one window, and ensuring waiting states and approval prompts are never buried.

## Decisions

### Runtime Stack & Footprint

- **Tauri 2 + Rust headless core + TypeScript/React UI:** The UI talks to the core over a local HTTP/WebSocket API rather than Tauri `invoke()`. Using the system WebKit shell keeps empty-window memory low (~96 MB vs. ~364 MB for Electron), renders web artifacts and diffs natively, and keeps the same UI protocol usable from remote browsers.
- **Sync threads & lean dependencies:** `nunchiro-core` stays synchronous with minimal runtime dependencies and one shipped binary (`nunchiro`, serving both CLI commands and `nunchiro serve`). `app/src-tauri` stays in its own Cargo workspace.
- **Memory budget:** Total memory is measured with `footprint` summed over the core, desktop window, WebKit helpers, and PTY holders with the window open and closed; agent processes are reported separately.

### Process Model & Session Lifetime

- **Headless core daemon (`nunchiro serve`) + per-session holders (`nunchiro hold`):** The core owns session state, hook intake, and the decision queue; per-session holders keep agent PTYs alive across core exits, crashes, or updates by default (with a setting to end sessions when the app quits).
- **Local IPC:** CLI and hooks connect over a Unix socket in Nunchiro's data directory. The window connects over loopback HTTP/WebSocket (`127.0.0.1` only by default), authenticated by a per-start owner-only token and checked against an `Origin` allowlist (opaque/`null` origins are refused; tokens never appear in URLs or logs).
- **Opt-in remote browser access:** Off by default. When enabled, the core also binds to the host's Tailscale addresses, never `0.0.0.0`, and requires one-time local approval for each new device.

### Agent Connections & Waiting Detection

- **Unmodified user-installed CLIs:** Claude and Codex subscription sessions run the user's own installed, unmodified `claude` or `codex` interactively inside a PTY behind replaceable transcript and screen adapters. Nunchiro never edits `~/.claude` or `~/.codex` and delivers hooks/skills through per-session flags (`--settings`, `--plugin-dir`, opt-out supported). Other agents connect over ACP.
- **Explicit send only:** Nunchiro writes prompts to an agent PTY only on an explicit user or authorized command, never on its own initiative. Answering terminal cursor-position and device-attribute queries (CPR/DA) is terminal emulation, not user input.
- **Codex hook trust:** `--dangerously-bypass-hook-trust` is passed with injected hooks only when Nunchiro's hooks are provably the sole Codex hook source; any user, `CODEX_HOME`, repository, or plugin hook configuration disables injection so waiting falls back to transcript and screen observation.
- **Three-source waiting detection:** Waiting states combine hooks, transcript turn state, and terminal screen inspection (catching startup dialogs and prompts hooks miss). A blocking hook waits a bounded time and fails open to the agent's own prompt, never auto-approving.

### Authority & Trust Boundaries

- **Local agent CLI authority:** Same-user processes, including session agents driving `nunchiro` with a per-session environment token, may invoke owner workspace commands (start, stop, restart, read, message, worktrees, layout) under the local-user threat model, with explicit restrictions:
  - Human-only actions (window-only core operations that no agent token or owner socket may trigger): approving a widget or integration source, enabling verified-yes permission answers for a project, and approving an artifact library.
  - Session close from a session caller may close only itself or child sessions it spawned; the owner window may close any session.
  - Tool permission requests and dialog answers stay with the user unless explicitly opted in per project.
  - Delivery verifies the target agent is alive and waiting for input; otherwise sends wait in a visible, cancelable queue.
- **Agent CLI grants threat model:** Session tokens govern agents calling `nunchiro`; they are not an OS isolation boundary against arbitrary hostile processes running as the same local user.

### Workspace Layout, Board, Worktrees & Media

- **Layout & decision queue:** Chat sits in the center with a per-session side pane (PTY, extra shells, browser, previews) and configurable widget bars. Waiting items appear on session rows in the tree and in the Decisions widget.
- **Board:** Generic user-defined kanban columns supporting automatic session cards, task cards (attaching worker sessions), and a file/command JSON card integration contract.
- **Worktrees & images:** Sessions open in the project directory by default and may move to `~/.nunchiro/worktrees/<repo>/<session>` (configurable). Pasted images are saved under Nunchiro's data folder and passed by path without modifying the system clipboard.

### Artifacts & Outbound Network Policy

- **No Nunchiro servers, zero telemetry:** Nunchiro runs no hosted servers of its own and sends no telemetry. The window CSP (`connect-src 'self' ws://127.0.0.1:*`) prevents the webview from making direct outbound calls.
- **Approved opt-in outbound paths:** Every outbound caller requires an explicit amendment, fixed host/path rules, cleared environment, HTTPS without redirects, and strict size/time caps:
  1. **Theme catalog browse (opt-in):** Fetches a pinned theme repository index and visible theme files through `/usr/bin/curl -q` with cleared environment; the core parses and forwards validated color hex values only.
  2. **Live PR status & confirmed merge (opt-in):** Runs the user's own logged-in `gh` CLI (fixed argument vector, no shell, batched per repository, never reads or stores tokens). Nunchiro merges only after explicit confirmation (`gh pr merge --match-head-commit`) and creates no PRs or comments.
  3. **Artifact script libraries (per-library exact-version approval):** Unpinned versions and hash mismatches are refused. After owner approval in the window (or per-library auto-allow matching a build-time SRI manifest), the core fetches the exact file once from an allowlisted CDN host into a hash-pinned local cache and serves future loads offline.
  4. **Claude usage quota (opt-in, manual refresh):** Reads the OAuth access token in memory per manual refresh and performs a single HTTPS GET to `https://api.anthropic.com/api/oauth/usage` with the token on stdin; neither token nor response is stored or logged.
  5. **Codex reset tickets (opt-in, manual refresh / owner policy):** Runs the user's own `codex` CLI in read-only app-server mode for the chosen `CODEX_HOME`, never reading `auth.json` or calling OpenAI hosts directly.

### Licensing & Code Reuse

- **MIT License:** Nunchiro is published under the MIT license.
- **Code reuse policy:** Fork nothing. Finished code may be lifted only from MIT-licensed projects with third-party notices preserved in `docs/reuse-ledger.md`; Apache-2.0 projects inform structure only; copyleft or unclear licenses inform ideas only.
- **Naming:** Product labels refer to agents as "Claude" or "Codex" without embedding third-party product marks in the application name.

## Consequences

- Architectural evolutions (default-deny request access, crate boundaries, wire contracts, and structural ratchets) preserve these founding constraints: zero new third-party runtime crates, single binary, low idle footprint, sync threads, separate `app/src-tauri` workspace, and explicit opt-in outbound paths.
