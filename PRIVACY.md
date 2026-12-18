# Privacy

> Draft updated for v1 review — pending owner sign-off before public release. Nothing in this file is approved yet.

Nunchiro has **no telemetry**: it sends no usage data, crash reports or analytics anywhere. It does not call a model
itself. When Nunchiro runs `gh`, it sets `GH_TELEMETRY=0`.

What leaves your Mac is listed below. `tests/scenario/test_outbound_hosts.py` fails when the shipped source names an
`https://` host that the tables below do not name, so a new connection cannot ship unlisted.

## What Nunchiro connects to by itself

| Host | When | What is sent |
|---|---|---|
| `registry.npmjs.org` | When the app reads the state of installed agent tools (Claude Code, Codex, Gemini CLI, opencode): at most once an hour for each installed tool | The public package name, to read its latest version |
| `github.com` | Only in the official signed release: an automatic update check at most once every 24 hours after a successful check (retrying every 10 minutes after a failed check; can be disabled in Settings > About) for `latest.json` in this repository's GitHub Releases, plus downloading the signed update archive when a newer verified release is found | Plain download requests |
| `github.com` | Pull request badges and actions, through your own `gh` sign-in; "Install and restart" of a folder build reads `main` of this repository | What `gh` and `git` send for your account and repository |

## What connects only when you act

| Host | When | What is sent |
|---|---|---|
| `cdnjs.cloudflare.com`, `cdn.jsdelivr.net`, `unpkg.com`, `cdn.tailwindcss.com`, `code.jquery.com` | After you approve a script library that an artifact page names: the file is downloaded once at its pinned version, then served from the cache | A download request for that file |
| `api.anthropic.com` | Only when "Ask Anthropic for Claude usage" is on in Settings > Usage (off by default) and you press Refresh: one HTTPS GET to `https://api.anthropic.com/api/oauth/usage` per press, never on a timer and never retried | Your Claude login token, read from the macOS Keychain into memory only, to read that account's usage numbers. Nunchiro keeps only the numbers; it never stores or logs the token or Anthropic's raw reply |
| `raw.githubusercontent.com` | "Browse themes online" in the theme settings | Download requests for theme files at a pinned commit |
| `raw.githubusercontent.com` | "Browse plugins" on the Plugins page and `nunchiro plugin catalog` or `install`; the kill list also on each install and, while a plugin installed from the catalogue is in its folder and the last read is over 6 hours old (after a failed attempt, not again for 15 minutes), when the window opens or comes back into focus, the palette or the Plugins page lists plugins, or a plugin panel or command runs; a plugin check never reads it | Download requests for this repository's plugin catalogue and its kill list, and for a plugin's files at its pinned commit |
| `www.google.com`, `duckduckgo.com`, `www.bing.com`, `kagi.com` | A search typed in the browser widget goes to the engine you chose; pages you open there load as in any browser | Your search text |
| `claude.ai` | A claude.ai artifact link in a chat shows as a link; it opens when you click it | Nothing until you click |
| `accounts.google.com` | When you press Sign in on the Antigravity card with a Google account: Google's sign-in page opens in your browser | Nothing from Nunchiro: your browser loads the page. An address you paste back after signing in on another device goes only to the Antigravity agent on your own computer |
| `storage.googleapis.com` | When you press Install runtime on the Antigravity card: downloads the pinned Antigravity runtime archive from Google's `storage.googleapis.com/antigravity-public/antigravity-cli/` folder | A plain download request for that pinned archive |

## Links only

These hosts appear only as links you can click (install pages, documentation, credits) or as text. Nunchiro does not
contact them.

| Host | Why it is named |
|---|---|
| `cli.github.com`, `git-scm.com`, `gitlab.com`, `gitea.com`, `learn.microsoft.com`, `www.npmjs.com` | Install and help links in Settings > Git |
| `code.claude.com`, `docs.claude.com`, `developers.openai.com`, `pi.dev` | Agent install and documentation links |
| `platform.claude.com` | The source of the price list behind cost estimates, shown as text |
| `www.svengreb.de` | A theme credit |
| `api.cdnjs.com` | The source of the library hashes that ship with the app; read when the list was made, not at run time |

## Optional local macOS permissions (Nunchiro Hands)

Everyday-life bots and Mac app control run through a separate nested helper (`Nunchiro Hands.app`, staged at
`~/Library/Application Support/Nunchiro/Nunchiro Hands.app`) so the main `Nunchiro.app` bundle holds zero Calendar,
Reminders, or Automation entitlements. The optional macOS permissions below are requested only when you enable and use
those features:

- **Calendar** and **Reminders** — read and update local Calendar and Reminders entries for allowed bots or approved Outbox cards.
- **Automation (Notes)** — read local Apple Notes through the isolated helper.
- **Accessibility** — execute closed, allowlisted Mac app actions under time-limited leases and a global stop key.
- **Screen Recording (macOS 15.2+)** — stream a single allowed window to the local Hands Control Pane and capture local witness frames.

Nunchiro itself uploads nothing from `Nunchiro Hands`: live video frames stay local on your Mac and are never sent to
agents. However, text or data a bot reads through Hands (Calendar, Reminders, Notes, or Mac app snapshots) enters that
bot's agent session and may reach its model vendor (see [What Nunchiro does not control](#what-nunchiro-does-not-control)).
Calendar or Reminders entries you approve for writing can also sync through your own calendar or reminders account.

## What Nunchiro does not control

- **Your agents.** Claude Code, Codex and other agents talk to their own vendors with your own sign-in. Their traffic
  goes directly from the agent; Nunchiro does not read, proxy or change it. Each vendor's own privacy terms apply.
- **Other Macs you add.** Machines in Settings > Advanced > Machines connect over your own SSH configuration.
- **Git.** Agents and you can fetch from and push to your repositories' remotes.

Everything Nunchiro stores stays on your Mac in `~/.nunchiro`, `~/Library/Application Support/Nunchiro/` (staged
`Nunchiro Hands` helper and local update metadata), `~/Library/WebKit/dev.nunchiro.app`,
`~/Library/Caches/dev.nunchiro.app`, and `~/Library/Preferences/dev.nunchiro.app.plist`.
