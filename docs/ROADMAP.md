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

### M3: Public Release Hardening (In Progress)
- [x] Signed, notarized release automation, CycloneDX SBOMs, and DMG packaging (`scripts/build-release.sh`)
- [x] In-app signed update feed check (daily automatic check and manual check) and one-click restart install
- [x] Sealed agent browser by default: agent browser spaces no longer start with your own logins (a one-time choice on existing installs, with a switch back)
- [ ] First-time-user pass on a clean Mac: install, first launch, every feature, button and menu, and uninstall, with the problems found fixed before release
- [ ] Final pre-release polish, release sign-off, and optional keybinding export/import
- [ ] English-first v1 release, with community and post-v1 localization coverage beyond existing partial translations

### M5: Everyday-Life Bots and Mac App Control (Desktop v1 Shipped)
- [x] Safety kernel for personal data: a bot that reads your mail or calendar cannot browse the open web, each bot can have its own browser profile, approval cards show exactly what will happen, and a payment ends with your own hand by default
- [x] Bot templates with a one-card install, a bot designer, custom bot portraits, routines that skip a run when nothing changed, and saved pages for daily briefings
- [x] Calendar, Reminders, Notes and Shortcuts through a separate background helper (`Nunchiro Hands.app`) that holds its own macOS permissions
- [x] Mac app control through a closed set of accessibility actions: an app allowlist, time-limited leases, a global stop key, and a live view of what the bot does

### M4: Mobile Companion (Post-v1)
- [ ] Native SwiftUI iOS companion app: watch and answer from your phone, per-device permissions, saved pages with a follow-up prompt, and opt-in alerts that carry no private content
