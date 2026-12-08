# Nunchiro Roadmap

## Goal

Build a fast, local-first macOS workspace for running coding agents in parallel with clear safety boundaries, reliable unattended orchestration, and low everyday friction.

## Milestones

### M1: Core Workspace, Settings Architecture & Multi-Machine Foundation (Done)
- [x] Reliable prompt delivery contract, session holders, and live core hot-swap (`serve update`)
- [x] Redesigned Settings architecture with project and remote machine scope bar
- [x] Multi-machine delegation, remote capacity admission, and per-place default machine
- [x] Antigravity ACP integration and expanded agent onboarding

### M2: Autonomy-First Orchestration & Board Visual Craft (In Progress)
- [x] Referee safety kernel: monotonic capability clamping, fail-closed outward guard, pre-write secret redaction, canonical checkout lock, and Seatbelt read-only probe
- [x] Unified Work Items on the task ledger (`settle`, `wait`, `ask`, `link`, `review`, `prove`, `take`, `hand`), observed worktree/PR items, and lock-free PR close guard
- [x] Board visual craft: 3-tier neutral layering, card anatomy with chip folding, pointer drag physics with drop-slot preview and edge auto-scroll, Details/History panel, and keyboard shortcuts
- [x] Live liveness watch (`liveness.rs`), frozen 6x6 policy engine (`interactive`, `unattended`, `classic`), 3-strike breaker, depth fence, and `agent failover`
- [ ] Phase 3 default flip: new places default to `seats = auto` and `profile = interactive` (existing places preserved) alongside updated `UO1/v2` unattended verification
- [ ] Phase 4 contract cleanup: remove legacy `advance.rs` and `REPORT.md` shims, trim orchestration guide to <= 80 lines, and add remaining per-project worktree base branch and per-machine mute-alert controls

### M3: Public Release Hardening (Next)
- [ ] Signed, notarized release automation and DMG packaging (`scripts/build-release.sh`)
- [ ] In-app signed update feed check and one-click restart install
- [ ] Full localization coverage across all shipped locales (`en`, `ko`, `ja`, `zh-Hans`, `zh-Hant`, `es-419`, `fr`, `pt`)
- [ ] Final pre-release polish and optional keybinding export/import

### M4: Mobile Companion (Later)
- [ ] QR-paired remote gateway and native iOS companion app
