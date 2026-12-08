# Nunchiro Roadmap

## Goal

Build a fast, local-first macOS workspace for running coding agents in parallel with clear safety boundaries, reliable unattended orchestration, and low everyday friction.

## Milestones

### M1: Core Workspace, Settings Architecture & Multi-Machine Foundation (Done)
- [x] Reliable prompt delivery contract, session holders, and live core hot-swap (`serve update`)
- [x] Redesigned Settings architecture with project and remote machine scope bar
- [x] Multi-machine delegation, remote capacity admission, and per-place default machine
- [x] Antigravity ACP integration and expanded agent onboarding

### M2: Autonomy-First Orchestration & Board Visual Craft (Done)
- [x] Referee safety kernel: monotonic capability clamping, fail-closed outward guard, pre-write secret redaction, canonical checkout lock, and Seatbelt read-only probe
- [x] Unified Work Items on the task ledger (`settle`, `wait`, `ask`, `link`, `review`, `prove`, `take`, `hand`), observed worktree/PR items, and lock-free PR close guard
- [x] Board visual craft: 3-tier neutral layering, card anatomy with chip folding, pointer drag physics with drop-slot preview and edge auto-scroll, Details/History panel, and keyboard shortcuts
- [x] Live liveness watch (`liveness.rs`), frozen 6x6 policy engine (`interactive`, `unattended`, `classic`), 3-strike breaker, depth fence, and `agent failover`
- [x] Phase 3 default flip: new places default to `seats = auto` and `profile = interactive` (existing places preserved) alongside updated `UO1/v2` unattended verification
- [x] Phase 4 contract cleanup: remove legacy `advance.rs` and `REPORT.md` shims, trim orchestration guide to <= 80 lines, and add remaining per-project worktree base branch and per-machine mute-alert controls

### M3: Public Release Hardening (Next)
- [ ] Signed, notarized release automation and DMG packaging (`scripts/build-release.sh`)
- [ ] In-app signed update feed check and one-click restart install
- [ ] Full localization coverage across all shipped locales (`en`, `ko`, `ja`, `zh-Hans`, `zh-Hant`, `es-419`, `fr`, `pt`)
- [ ] Final pre-release polish and optional keybinding export/import
- [ ] Sealed agent browser by default: agent browser spaces no longer start with your own logins (a one-time choice on existing installs, with a switch back)

### M4: Mobile Companion (Later; phone web app first)
- [ ] Phone web app over Tailscale HTTPS: watch and answer from a paired phone, per-device permissions, saved pages with a follow-up prompt, and opt-in alerts that carry no private content
- [ ] Native iOS companion app, only if the web app proves not enough (access without Tailscale, unreliable alerts, or a need for native iOS features)

### M5: Everyday-Life Bots and Mac App Control (Later)
- [ ] Safety kernel for personal data: a bot that reads your mail or calendar cannot browse the open web, each bot can have its own browser profile, approval cards show exactly what will happen, and a payment ends with your own hand by default (a dedicated card with a limit set by its issuer is an advanced opt-in)
- [ ] Bot templates with a one-card install, a bot designer, custom bot portraits, routines that skip a run when nothing changed, and saved pages for daily briefings
- [ ] Calendar, Reminders, Notes and Shortcuts through a separate background helper that holds its own macOS permissions
- [ ] Mac app control through a closed set of accessibility actions: an app allowlist, time-limited leases, a global stop key, and a live view of what the bot does
