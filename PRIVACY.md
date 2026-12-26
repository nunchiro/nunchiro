# Privacy

Nunchiro has **no telemetry**. It sends no usage analytics or crash reports. When Nunchiro runs `gh`, it sets
`GH_TELEMETRY=0`. Nunchiro makes no model API calls of its own. Your agent CLIs make those calls.

The version-check turn is **off by default (opt-in)**. Only if you enable `agents.version_check_turn` with
`nunchiro account version-check on` does Nunchiro run a short test turn through your Claude Code or Codex CLI
for a new version. It uses your default account and counts against your plan.

A test checks most shipped source files for `https://` hosts that are not listed here.

## What Nunchiro connects to by itself

| Host | When | What is sent |
|---|---|---|
| `registry.npmjs.org` | When the app reads the state of installed agent tools (Claude Code, Codex, Gemini CLI, opencode): at most once an hour for each installed tool | The public package name, to read its latest version |
| `github.com` | Only in the official signed release: an automatic update check at most once every 24 hours after a successful check (retrying every 10 minutes after a failed check; can be disabled in Settings > About) for `latest.json` in this repository's GitHub Releases, plus downloading the signed update archive when a newer verified release is found | Plain download requests. GitHub may redirect downloads to its file hosts |
| `fonts.googleapis.com`, `fonts.gstatic.com` | When an artifact or web widget page uses Google Fonts, without a separate network approval | Font requests and your IP address |

## What connects when you act or enable a feature

| Host | When | What is sent |
|---|---|---|
| `github.com`, `api.github.com` | Pull requests, issues, opt-in live badges (with them on, also the list of merged pull requests, at most every 10 minutes for each repository shown) and configured GitHub triggers through `gh`. "Install and restart" of a folder build reads this repository's `main` | Account and repository requests through `gh` or `git` |
| `gitlab.com` or your own GitLab host | The Issues tab for GitLab projects | Issue requests through your signed-in `glab` |
| Your Git remotes | Clone or push from the window. Optional default branch updates fetch every 15 minutes for eligible idle projects (off by default) | Git requests and any commits you push |
| Agent vendors | Version-check turns when enabled | A fixed request to reply "ok" through your agent CLI |
| OpenAI through your `codex` | With `usage.codex_resets` enabled (off by default), refresh usage or use a reset under your policy | Account rate-limit or reset requests |
| Vendor and package registry hosts | Update an agent or enable idle auto-update (off by default) | Requests from the updater, such as `claude update` or `npm install -g` |
| Any HTTPS or secure WebSocket host, including local ports | After you allow network access for an artifact page | Requests and data the page chooses to send |
| Hosts named by an approved plugin or web widget | When it uses its granted network access | Requests and data from the plugin or widget |
| `cdnjs.cloudflare.com`, `cdn.jsdelivr.net`, `unpkg.com`, `cdn.tailwindcss.com`, `code.jquery.com` | After you approve a script library that an artifact page names: the file is downloaded once at its pinned version, then served from the cache | A download request for that file |
| `api.anthropic.com` | Only when "Ask Anthropic for Claude usage" is on in Settings > Usage (off by default) and you press Refresh: one HTTPS GET to `https://api.anthropic.com/api/oauth/usage` per press, never on a timer and never retried | Your Claude login token, read from the macOS Keychain into memory only, to read that account's usage numbers. Nunchiro keeps only the numbers; it never stores or logs the token or Anthropic's raw reply |
| `raw.githubusercontent.com` | "Browse themes online" in the theme settings | Download requests for theme files at a pinned commit |
| `raw.githubusercontent.com` | "Browse plugins" on the Plugins page and `nunchiro plugin catalog` or `install`; the kill list also on each install and, while a plugin installed from the catalogue is in its folder and the last read is over 6 hours old (after a failed attempt, not again for 15 minutes), when the window opens or comes back into focus, the palette or the Plugins page lists plugins, or a plugin panel or command runs; a plugin check never reads it | Download requests for this repository's plugin catalogue and its kill list, and for a plugin's files at its pinned commit |
| `www.google.com`, `duckduckgo.com`, `www.bing.com`, `kagi.com` | A search typed in the browser widget goes to the engine you chose; pages you open there load as in any browser | Your search text |
| `claude.ai` | A claude.ai artifact link in a chat shows as a link; it opens when you click it | Nothing until you click |
| `accounts.google.com` | When you press Sign in on the Antigravity card with a Google account: Google's sign-in page opens in your browser | Nothing from Nunchiro: your browser loads the page. An address you paste back after signing in on another device goes only to the Antigravity agent on your own computer |
| `storage.googleapis.com` | When you press Install runtime on the Antigravity card or enable idle auto-update for an installed runtime (off by default), Nunchiro downloads the pinned Antigravity runtime archive from Google's `storage.googleapis.com/antigravity-public/antigravity-cli/` folder | A plain download request for that pinned archive |
| `openrouter.ai` | Only when you press Sign in on the OpenRouter card in Settings > Providers, refresh OpenRouter credits, run an OpenRouter-backed seat, or press Check online (openrouter.ai) in Model Intelligence: OAuth PKCE sign-in opens in your browser, the core exchanges the one-time code for an API key stored in the macOS Keychain, core reads `/api/v1/key` and `/api/v1/credits` (cached 60 seconds), and explicit Model Intelligence online checks read the public `/api/v1/models` catalog with no credentials | Your one-time PKCE code during sign-in, your OpenRouter API key in the Authorization header for key/credit reads, prompts only for seats you run through OpenRouter, or a plain unauthenticated GET request (no key or prompts) when you press Check online in Model Intelligence. Nunchiro never writes the key to disk or logs |

## Links only

These are examples of links and text shown in the app, including links to other agent vendors' install and help
pages. Displaying a link does not contact the site.

| Host | Why it is named |
|---|---|
| `cli.github.com`, `git-scm.com`, `gitea.com`, `learn.microsoft.com`, `www.npmjs.com` | Install and help links in Settings > Git |
| `code.claude.com`, `docs.claude.com`, `developers.openai.com`, `pi.dev` | Agent install and documentation links |
| `platform.claude.com` | The source of the price list behind cost estimates, shown as text |
| `www.svengreb.de` | A theme credit |
| `api.cdnjs.com` | The source of the library hashes that ship with the app; read when the list was made, not at run time |

## Optional local macOS permissions

Pages in the built-in browser may request **Camera** and **Microphone** access.

Everyday-life bots and Mac app control run through a separate nested helper (`Nunchiro Hands.app`, staged at
`~/Library/Application Support/Nunchiro/Nunchiro Hands.app`) so the main `Nunchiro.app` bundle holds zero Calendar,
Reminders, or Automation entitlements. The optional macOS permissions below are requested only when you enable and use
those features:

- **Calendar** and **Reminders** — read and update local Calendar and Reminders entries for allowed bots or approved Outbox cards.
- **Automation (Notes)** — read local Apple Notes through the isolated helper.
- **Accessibility** — execute closed, allowlisted Mac app actions under limited leases (the trusted app profile has no total time limit) and a global stop key.
- **Screen Recording (macOS 15.2+)** — stream a single allowed window to the local Hands Control Pane and capture local witness frames.

Nunchiro itself uploads nothing from `Nunchiro Hands`: live video frames stay local on your Mac and are never sent to
agents. However, text or data a bot reads through Hands (Calendar, Reminders, Notes, or Mac app snapshots) enters that
bot's agent session and may reach its model vendor (see [What Nunchiro does not control](#what-nunchiro-does-not-control)).
Calendar or Reminders entries you approve for writing can also sync through your own calendar or reminders account.

## Optional listeners

Browser access is off by default. When enabled, the listener accepts pairing requests and authenticated WebSocket
connections over plain HTTP on loopback and this Mac's Tailscale addresses. It serves no web pages.
Tailscale protects traffic between devices. The webhook listener is local only.

## What Nunchiro does not control

- **Your agents.** Claude Code, Codex and other agents talk to their own vendors with your own sign-in. Their traffic
  goes directly from the agent; Nunchiro does not read, proxy or change it. Each vendor's own privacy terms apply.
- **Other Macs you add.** Machines in Settings > Advanced > Machines connect over your own SSH configuration.
- **Git.** Agents and you can fetch from and push to your repositories' remotes.

## Local storage

Nunchiro stores local data in `~/.nunchiro`, `~/Library/Application Support/Nunchiro/` (staged
`Nunchiro Hands` helper and local update metadata), `~/Library/WebKit/dev.nunchiro.app`,
`~/Library/Caches/dev.nunchiro.app`, and `~/Library/Preferences/dev.nunchiro.app.plist`.
Secrets such as Hands passwords and core startup secrets use the login Keychain. Worktrees default to
`~/nunchiro/worktrees` with the standard data folder. Installing the CLI adds a link at `~/.local/bin/nunchiro`.
