# Security architecture and threat model

Nunchiro runs coding agents and personal assistants on your Mac, as your macOS user. It limits what they can do in
specific places. It does not make an untrusted agent safe. This page says what Nunchiro enforces, what it depends on,
and what it does not protect you from.

## What Nunchiro guarantees

These rules are enforced by code or by the release build, not by instructions to an agent.

### The app

- **G1. No entitlements on the main app.** The release build stops if `Nunchiro.app` carries any entitlement, or any
  privacy usage text other than Camera and Microphone. Those two are for web pages in the built-in browser.
- **G2. Signed and notarized.** Official releases are signed from the inside out with a Developer ID and the hardened
  runtime, then notarized and stapled. The build checks the result with Gatekeeper.
- **G3. Verified updates.** The app offers an update only after it checks the signature, the signed version and a
  minimum version. A web page in the app cannot choose where updates come from.

### Mac app control (Nunchiro Hands)

- **G4. A separate helper.** `Nunchiro Hands.app` holds exactly two entitlements: Calendar data and Apple Events.
  Accessibility and Screen Recording are macOS permissions that you grant to this helper, not to the main app. The
  core service and the helper check each other's code signature.
- **G5. Closed actions on allowed apps.** An agent can use only a fixed list of actions, on apps that you allowed.
  Nunchiro itself, password managers, Keychain Access, System Settings, terminals and system security dialogs are
  always refused.
- **G6. Limited leases.** Control is granted for one app to one chat, held in memory only. By default a lease ends
  after 60 minutes, 150 actions or 10 idle minutes. If you choose the "trusted app" profile, the lease has no total
  time limit: it ends with the chat, after 500 actions or after 30 idle minutes.
- **G7. You confirm or act on risky steps.** A step that Nunchiro classifies as outward or destructive needs your approval on a
  card, in every profile. Nunchiro never performs a payment step: it hands the step to you.
- **G8. A visible cursor and a global stop.** A bot cursor shows where Hands acts. `⌃⌥⌘.` stops all Hands control. The
  stop survives a restart, and only "Resume Hands" in the window on this Mac ends it. If the stop file cannot be read,
  Hands treats everything as stopped.
- **G9. Screen frames stay local.** Live view and witness frames stay in memory. Agents get no image. They do get the
  text of the app windows that you let them read.

### Secrets

- **G10. Keychain vault.** Passwords saved for Hands stay in your login Keychain and do not sync. Only the signed helper
  is on the access list. Agents and the core see names, never values. Each sign-in needs your click. Touch ID or your Mac
  password unlocks the vault once for each run of the helper.
- **G11. Sign-in lock.** Before you type into an app that an agent uses, Nunchiro marks that app's process. Agents then get no
  text or picture from it until the process ends, the form is proved gone, or you clear the lock. Time never clears it.

### Agents

- **G12. Home assistants are confined.** Home seats using the built-in OpenAI CLI integration or ACP (Agent Client Protocol) agents run in a macOS
  sandbox. It denies file writes outside their own folders and folders you granted, and denies reads of common secret stores
  such as `~/.ssh`, `~/.aws` and Keychain files. If the sandbox cannot start, the assistant does not start. Home seats using
  the built-in Anthropic CLI integration use launch limits and a tool hook. This control covers files, not network access.
- **G13. Outward actions ask first.** Recognized mail, calendar, posting and publishing actions wait for a card that
  shows the whole call. Approval has a 10-second undo, then works once, within 10 minutes. See N3 for the limits.
- **G14. Review rules fail closed.** The review mode for agent changes is Always, Auto (the default) or Manual. Paths you list
  as protected need a reviewer in all three modes. Renames count as both paths. If Nunchiro cannot read the diff, it
  asks for a review. The protected list is empty until you fill it.
- **G15. One writer at a time.** When a work item moves from a running writer to a new agent, Nunchiro stops the old agent
  first. It starts the new agent only after it proves that the old process group ended. An ACP target cannot start with
  a broader permission mode than the source.
- **G16. No start above the own mode.** A session cannot start a Claude or Codex session on the same Mac in a higher
  permission mode than its own. A seat that Nunchiro starts for a task takes the lower of the project's seat setting and
  the lead's mode. Nunchiro checks this again directly before the start. Only for an agent that replaces a stopped
  writer, the lead's mode at the decision counts, so that the task keeps a writer. The rule does not cover ACP agents,
  starts on another machine, or sessions that already run. It also does not cover a Shell session that an agent opens
  and in which it starts an agent itself.

## What Nunchiro trusts (TCB)

If one of these fails or is compromised, the guarantees above may not hold.

- **T1. macOS.** The kernel, the sandbox, the privacy permission system, the Keychain, code signing, Gatekeeper and
  Apple's notary service.
- **T2. Your user account and its file permissions.** Nunchiro stores its state in files that your user owns.
- **T3. The tools you installed and signed in.** This includes agent CLIs, ACP agents, `gh` and
  `git`. They use your accounts and their own settings.
- **T4. Your approvals.** A Yes on an Outbox, merge, Hands or permission card is an instruction. Nunchiro follows it.
- **T5. The release keys and GitHub.** Updates depend on the project's signing keys and come from GitHub Releases.

## What Nunchiro does not guarantee

- **N1. What AI vendors do with your data.** Agents send prompts, code and context directly to their vendors under
  your accounts. Text that an agent reads through Hands can go there too. The vendors' terms apply.
- **N2. Safety on a compromised Mac.** Nunchiro does not protect you from a compromised macOS, or from malware that
  runs as your user.
- **N3. Detection of every outward action.** The Outbox gate matches tool names and command text. A script, an alias or
  a command built at run time can pass it. `git push` and `gh pr create` do not ask. For the OpenAI CLI integration, the gate also depends on
  a hook: if the hook fails, times out or is not trusted by a new CLI version, the action can run.
- **N4. A sandbox for project sessions.** By default, agents in your projects are not sandboxed by Nunchiro. They run as your user,
  with the permission mode you chose. A malicious repository, build script or dependency that you let an agent run can
  do what your user can do.
- **N5. Protection from prompt injection.** Text from the web, mail or a repository can mislead an agent. The controls
  above limit some results. They do not stop the cause.
- **N6. Encryption for optional browser access.** Access from another device is off by default. When it is on, paired
  browsers use plain HTTP on this Mac and its Tailscale addresses. Protection between devices comes from Tailscale.
- **N7. Full network isolation for artifact pages you approve.** After you allow network access, a page can reach any `https:` host,
  and can open a connection to a local port on your Mac.
- **N8. Freedom from bugs.** Nunchiro is pre-release and is not formally verified.

Found a problem? Report it privately. See [SECURITY.md](../SECURITY.md). Network connections are listed in
[PRIVACY.md](../PRIVACY.md).
