# Nunchiro Architecture

Nunchiro is a local-first macOS workspace for running coding agents in parallel. A single headless daemon (`nunchiro serve`) owns agent PTYs, session state, approval queues, and safety policy; every user surface is a thin client over its local IPC contract.

## Bird's-Eye View

- **Headless core (`crates/nunchiro-core`):** owns sessions, per-session PTY holders (`nunchiro hold`), transcript/screen observers, decision queues, domain stores, and access gates.
- **CLI & MCP (`crates/nunchiro`):** same binary as the daemon; talks to `nunchiro serve` over a local Unix socket (`one request -> one reply`).
- **Desktop shell (`app/src-tauri`):** thin Tauri 2 window (separate Cargo workspace) hosting the React/Vite UI (`web/`) over loopback HTTP/WebSocket with a per-start token and strict `Origin` checks.
- **Local helper (`helper/`, `Nunchiro Hands.app`):** isolated macOS Swift helper bundle (`LSUIElement`) executing verified Layer 1 structured bridges and Layer 2 Accessibility verbs over the local Unix socket with mutual code-signature checks and a dedicated kill switch.

## Target Crate DAG & Internal Layers

```text
                      nunchiro-vocab
        (serde only; no fs/process/net/clock; IDs, AgentKind,
         SessionState, PermissionChoice, caller classes, Access types,
         Place/Seat views, Refusal value, normalize_host)
                   /                       \
                  /                         \
        nunchiro-wire                  nunchiro-safety
  (vocab + serde + serde_json;     (vocab only; #![no_std] + alloc;
   domain Request/Reply enums,      pure decisions: fn(facts) -> Result,
   access rows beside variants,     authorize() -> Authorized<R>,
   domain refusal codes, Envelope,  target-bound consuming permits;
   Unknown { kind, raw } rule,      7 #![forbid] lints, Clippy bans,
   off-by-default `schema` feature) closure + manifest + purity proofs)
                   \                       /
                    \                     /
                         nunchiro-core
        L5 transports   http, server (must not route on Request variants)
        L4 dispatch     authorize -> route by Lock -> handler (target layer)
        L3 registry     sessions (entries, PTYs, Delivery; one Mutex<Sessions>)
        L2 domains      api, ledger, team, board, queue, machines, accounts,
                        schedule, acp, browser, git/worktree, safety adapters
                        (facts down, effects up; no call into L3)
        L1 platform     store, process, dirfd, peer, logs, pty, holder,
                        proc_id, identity, login_path, user_env, opener,
                        keep_awake, stop, replay, scrollback, governor,
                        start_secrets
                             |
                        nunchiro (CLI, serve entry, MCP)

Separate workspaces (path dependencies only):
  app/src-tauri -> vocab, wire, safety
  helper/       -> vocab, wire

Generated surfaces (never hand-edited once generated):
  web/src/wire/<domain>.gen.ts, docs/api/schema/<domain>.json,
  docs/api/access/<domain>.snap, docs/cli/<group>.md
```

**Current state vs. target:** The workspace now has all five planned Rust runtime crates (`crates/nunchiro-vocab`, `crates/nunchiro-wire` with the `HandsReq`/`HandsReply` pilot and generated `web/src/wire/hands.gen.ts` + `docs/api/schema/hands.json`, `crates/nunchiro-safety`, `crates/nunchiro-core`, and `crates/nunchiro`) plus the database engine `crates/nunchiro-store`, which nothing calls yet ([ADR 0003](docs/adr/0003-workspace-crate-admission.md), amendment of 2027-01-02), and the separate `app/src-tauri` workspace. `architecture/layers.toml` enforces the `L1`–`L5` boundaries inside `crates/nunchiro-core/src/`, `r2_legacy_request_variants` freezes the legacy flat `Request` enum so new domains land in `nunchiro-wire`, and remaining per-domain wire migrations follow along these borders under the crate admission rule ([ADR 0003](docs/adr/0003-workspace-crate-admission.md), [ADR 0004](docs/adr/0004-single-wire-contract-no-dto.md)).

## Absence Invariants

| Invariant | Enforcer |
|---|---|
| Lower `nunchiro-core` layers never gain new upward imports (`L1`..`L5`) or new production `use super::*` | `scripts/arch-edges.py` + `architecture/layers.toml` + `architecture/back-edges.baseline` (CI `lint` via `.github/scripts/ratchets.py`) |
| No new variants in legacy flat `Request` (`R2`), no new `Request::` routing in transports (`server/`, `http/`, `sessions.rs`), no spread of `Mutex<Sessions>`, no growth in `Sessions` surface, no new `include_str!(*.rs)` scans, no new hand-typed `op:` / `json!({"op"` copies, and no new external imports of `sessions::tests` | `scripts/arch-ratchet.py` + `architecture/metrics.baseline` (CI `lint`) |
| Production source files stay `<= 2,000` lines; functions stay `<= 100` code lines keyed by `path::Type::name`; inline `#[cfg(test)]` stays `<= 50` lines in unlisted files; `#[path]` is restricted to `#[cfg(test)]` sibling `*_tests.rs` or `tests/fixtures/` | `.github/scripts/ratchets.py`, `scripts/file-size-ratchet.sh`, `scripts/fn-sizes.py`, `scripts/arch-ratchet.py` (`architecture/{fn-sizes,inline-tests,path-attr}.baseline`) |
| No personal paths, personal emails, leaked secrets, or private work IDs enter tracked files or commit/PR messages | `scripts/check-personal-data.sh`, `scripts/check-messages.sh`, `gitleaks` (CI `lint`) |
| Memory is context, never permission (safety gates cannot elevate authority from memory content) | `crates/nunchiro-core/src/gate_memory_tests.rs` (retired per gate only after pure `nunchiro-safety` proof) |
| Refusal messages stay typed and mapped without uncoded regressions | `web/tests/errors-core-reasons.spec.ts` (with `web/tests/core-reasons.ts`; CI page-free `lint` + `web`) |
| Pure `nunchiro-safety` crate cannot perform filesystem, process, network, env, or wall-clock I/O | `#![no_std]` (`extern crate alloc;` only), `#![forbid(unsafe_code, clippy::disallowed_methods, clippy::disallowed_types, clippy::disallowed_macros, clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro)]`, `crates/nunchiro-safety/clippy.toml` (`disallowed-{methods,types,macros}`), `crates/nunchiro-safety/tests/safety.rs` (dependency-closure, manifest, & purity proofs) |
| Every outward sink (seat text write, outbox emit, subprocess spawn) consumes a target-bound, non-`Clone` permit from `nunchiro-safety` | `crates/nunchiro-safety/src/outward.rs::decide_outward` -> consuming `OutwardPermit`: `OutboxEmit` 100% enforced (`hands/broker.rs::run_outbox_with_permit` + `sessions/outbox.rs::outbox_spend`; Layer 1 write ops refused on `Broker::run`, `Broker::run_detailed` private); `SeatTextWrite` 100% enforced across all production session PTY writes (`pty.rs::write_seat_text` -> `pty.rs::write_with_permit`; `Pty::write` private); `SubprocessSpawn` enforced on all `process.rs::run_capped` bounded spawns (`process/permit.rs::mint_spawn_permit` + `spawn_with_permit`), with remaining direct `Command::{spawn,output,status}` sites (`acp/client.rs`, `machines/channel.rs`, `holder/local.rs`, etc.) tracked for remaining burn-down; proved by `crates/nunchiro-core/src/outward_sinks_tests.rs` and `crates/nunchiro-safety/tests/safety.rs` |
| Exhaustive default-deny `Access` rows cover every `Request` variant with no `_` wildcard and fresh `docs/api/access/*.snap` | `crates/nunchiro-core/src/access/{table,corpus_tests,oracle_tests,transport_tests}.rs` + `docs/api/access/requests.snap` ([ADR 0002](docs/adr/0002-default-deny-request-access.md)) |

## Code Map (`crates/nunchiro-core/src/`)

| Area | Rule / Job | Owner file | Direct callers | Tests |
|---|---|---|---|---|
| Platform (`L1`) | Atomic stores, bounded subprocess/Git I/O, PTY & holder | `store.rs`, `process.rs`, `pty.rs`, `holder/` | Domain stores, `sessions/` | Inline in `store.rs`, `process.rs`, `pty.rs` |
| Request access & outward sinks | Default-deny `AccessRow` per request, outward tool & sink permits | `access()` beside each request (`crates/nunchiro-wire/src/`, `api/session.rs`, `api/machine.rs`), `access/table.rs`, `outward.rs`, `sessions/outbox.rs` | `server.rs`, `http/mod.rs`, `sessions/agent_calls.rs`, `sessions/tokens.rs`, `queue/hooks.rs`, `policy/gate.rs`, `acp/auto_rule.rs` | `access/{corpus,oracle,transport}_tests.rs`, `outward_*_tests.rs` |
| New-session permission mode (owner changes) | Per-agent permission flags, canonical modes, seat ceilings, launch permission selection, first mode of a start | `agent_permission.rs`, `caps.rs`, `caps/start_choice.rs`, `sessions/launch.rs` (`apply_permission`, `apply_acp_permission`), `sessions/launch_plan/` | `sessions/start.rs`, `sessions/spawn.rs`, `sessions/handoff.rs`, `sessions/model_mode.rs` | Inline in `agent_permission.rs`, `caps/{canonical,reach,reach_lineage}_tests.rs`, `caps/tests.rs`, `sessions/launch_vault_tests.rs` |
| Opening a session (owner changes) | Launch prep, args/env/grants, process spawn, worktree reserve | `sessions/start.rs`, `sessions/launch.rs`, `sessions/spawn.rs`, `sessions/worktrees.rs` | `server/start.rs`, `http/answer.rs`, `team.rs`, `sessions/launch_plan/` | `sessions/start/{tests,admission_tests}.rs`, `sessions/launch_vault_tests.rs`, `sessions/linked_worktree_tests.rs` |
| Closing a session | Who may close a session (owner, or a session closing itself / its own children), undo window, off-lock stop | `api/session.rs` (`SessionReq::Close`), `sessions/agent_calls.rs` (`check_agent`, `handle_agent`), `sessions/close.rs` (`close`, `close_off_lock`) | `server.rs`, `http/mod.rs`, `sessions.rs` | `access/corpus_tests.rs`, `sessions/tests.rs`, `sessions/reattach_tests.rs` |
| Session registry & restore | Live `Entry` map, `Sessions::handle`/`tick`, `sessions.json` save & restore | `sessions.rs`, `sessions/persist.rs` | `server.rs`, `http/mod.rs` | `sessions/tests.rs`, `sessions/reattach_tests.rs`, inline in `sessions/persist.rs` |
| Message queue & delivery | Where a message is kept until sent (`meta.send_queue`, `SendLog`, `EntryDelivery`) and tick flush / Enter verification | `delivery.rs`, `sessions/send.rs` (`send_inner`), `sessions/delivery.rs` (`EntryDelivery`), `sessions/deliver.rs` | `sessions.rs`, `sessions/agent_calls.rs`, `sessions/wake.rs`, `sessions/persist.rs` | `delivery_tests.rs`, `sessions/tests.rs`, `sessions/tests/hand_enter_tests.rs`, inline in `sessions/{send,deliver}.rs` |
| Continuity & failover | Handoff, failover, model/mode switch, wake delivery | `sessions/handoff.rs`, `sessions/failover.rs`, `sessions/model_mode.rs`, `sessions/wake.rs` | `sessions.rs`, `sessions/handoff_acp/`, `team/turnover.rs` | `sessions/tests.rs`, `sessions/wake_handed_tests.rs`, inline in `sessions/handoff.rs` |
| Answering a card | Who may answer a card (owner, verified relay `WindowAnswer`, paired browser, or granted agent) and card consumption | `crates/nunchiro-wire/src/approval.rs` (`Answer`, `WindowAnswer`), `grants.rs` (`check_answer`), `server/peer.rs`, `http/browser.rs`, `sessions/agent_calls.rs` (`answer_as_agent`), `sessions/answer.rs` (`answer`, `checked_card`) | `server.rs`, `http/answer.rs`, `sessions/agent_calls.rs` | `access/{corpus,oracle,transport}_tests.rs`, `server/tests.rs`, `server/hands_tests.rs`, `sessions/tests.rs`, inline in `sessions/answer.rs` |
| Decision queue & rooms | Pending approvals/questions, receipts, room messages | `queue/mod.rs`, `room.rs` | `sessions/observe.rs`, `sessions/answer.rs`, `sessions/room/` | `queue/*_tests.rs`, `sessions/room/tests.rs` |
| Conversation & transcripts | Transcript discovery, chat projection, search & recall | `waiting/transcript.rs`, `chat/service.rs`, `chat/search.rs` | `sessions/observe.rs`, `server.rs`, `http/mod.rs` | `waiting/transcript/tests.rs`, inline in `chat/search.rs` |
| Board storage & views | Where the Board saves (`<home>/board.json` & `board.toml`), card writes, Board projection | `board/persistence.rs` (`Disk::load`, `Disk::save`), `board/write.rs`, `board/mod.rs` | `board/items.rs`, `board/decisions.rs`, `sessions.rs`, `http/mod.rs` | `board/{card,items,work}_tests.rs`, inline in `board/write.rs` |
| Task ledger & schedules | Task state (`<home>/ledger.json`), task commands, scheduled runs | `ledger.rs`, `ledger/ops.rs`, `schedule/mod.rs` | `server.rs`, `http/mod.rs`, `sessions/seats.rs`, `policy/act.rs` | `ledger/*_tests.rs`, `ledger/tests.rs`, `schedule/tests.rs`, `schedule/routine_tests/` |
| Project Lead & bots (owner changes) | Which bot or session leads a project and where its chat lives | `sessions/seats.rs`, `team/place.rs`, `ledger/coordinate.rs` | `team.rs`, `team/turnover.rs`, `sessions/wake.rs`, `schedule/mod.rs`, `ledger/after.rs` | `team/tests.rs`, `team/tests/one_place.rs`, `sessions/tests/bot_project_tests.rs` |
| Agents, accounts & skills | Accounts, billing pools, ACP protocol, roles, skill library | `accounts.rs`, `acp/mod.rs`, `roles.rs`, `library/` | `sessions/launch_plan/`, `sessions/start.rs`, `ledger/staff.rs` | `accounts/tests.rs`, `codex_refresh_tests.rs`, inline in `acp/mod.rs` |
| Projects & Git | Repo tree, files, diff, confirmed push, worktree cleanup | `git_write.rs`, `worktree_clean.rs`, `files/`, `pr/` | `server.rs`, `http/mod.rs`, `sessions/worktrees.rs` | Inline in `git_write.rs`, `worktree_clean.rs`, `worktree_base_tests.rs`, `worktree_clean/blockers_tests.rs` |
| Tools, machines & Hands | Browser verbs, peer machines, widgets, Hands helper broker | `hands.rs`, `browser/mod.rs`, `machines.rs`, `pages/dispatch.rs` | `server/hands.rs`, `server/remote.rs`, `http/answer.rs`, `sessions/hands.rs` | `hands_tests.rs`, `browser/*_tests.rs`, `machines/*_tests.rs`, `sessions/hands_tests.rs` |
| Transports (`L5`) | Unix socket and loopback HTTP/WebSocket framing | `server.rs`, `http/mod.rs` | `crates/nunchiro/src/`, `app/src-tauri`, `web/` | `server/tests.rs`, `http/tests.rs`, `http/layout_tests.rs` |

### How to follow a change

1. Start at the owner file for the rule you are changing, not at a transport or UI caller.
2. Read its direct callers and the test file beside it before editing.
3. Check every sibling caller when a return value, refusal, or stored field changes.
4. Follow each effect to the file that owns its lock or disk/process I/O, and run the test beside that owner.

## Where Does X Go?

1. **New request or command:** Define new domain request/reply types in `crates/nunchiro-wire/src/<domain>.rs` ([ADR 0004](docs/adr/0004-single-wire-contract-no-dto.md); the flat `Request` in `crates/nunchiro-core/src/api.rs` takes no new variants), classify caller access explicitly in `access()` beside the new type (session and machine requests: `crates/nunchiro-core/src/api/`), which `crates/nunchiro-core/src/access/table.rs` calls (default-deny for non-owner callers per [ADR 0002](docs/adr/0002-default-deny-request-access.md)), add handler logic in the owning `L2` domain module rather than expanding `server/` or `http/`, wire CLI parsing in `crates/nunchiro/src/`, and keep `docs/api/schema/`, `docs/api/nunchiro-api.schema.json`, `docs/api/access/requests.snap`, and `docs/cli.md` updated.
2. **New safety gate:** Split pure decision logic (`fn(facts) -> Result<Permit, Refusal>`) from OS/disk fact loading. Keep loaders in `L1`/`L2` audited adapters; never read memory files or `Sessions` inside a decision function. Add tests proving memory content cannot alter authorization.
3. **New domain store:** Add an `L2` module under `crates/nunchiro-core/src/`, assign it to `L2` in `architecture/layers.toml`, use `L1` `store` helpers for persistence, and pass facts down / return effects up instead of importing `L3` (`sessions`).
4. **New approval card or UI surface:** Extend the `queue` / `api` wire contract once (no separate DTO copy), render in `web/src/` using design tokens from `web/src/tokens.css` (zero new raw color/size literals), and avoid adding hand-typed `op: '...'` literals outside the wire client layer.
5. **New test:** Small unit tests (`<= 50` lines) may sit inline beside pure code. Larger unit suites belong in a sibling `*_tests.rs` or `tests.rs` declared with `#[cfg(test)]`. Integration tests under `crates/*/tests/` must use `wait_until`/`wait_for` in `crates/nunchiro-core/tests/fixtures/home.rs` rather than hand-written `Instant::now() + ...` deadlines.

## Machine-Readable Maps & ADRs

- **Layer map & baselines:** [architecture/layers.toml](architecture/layers.toml), [architecture/back-edges.baseline](architecture/back-edges.baseline), [architecture/fn-sizes.baseline](architecture/fn-sizes.baseline), [architecture/inline-tests.baseline](architecture/inline-tests.baseline), [architecture/path-attr.baseline](architecture/path-attr.baseline), [architecture/metrics.baseline](architecture/metrics.baseline)
- **Architecture Decision Records:**
  - [ADR 0001: Founding decisions](docs/adr/0001-founding-decisions.md)
  - [ADR 0002: Default-deny request access](docs/adr/0002-default-deny-request-access.md)
  - [ADR 0003: Workspace crate admission](docs/adr/0003-workspace-crate-admission.md)
  - [ADR 0004: Single wire contract, no DTO layer](docs/adr/0004-single-wire-contract-no-dto.md)
  - [ADR 0005: Test layout and ratchets](docs/adr/0005-test-layout-and-ratchets.md)
  - [ADR 0006: Hands vault and zero-knowledge login (Proposed)](docs/adr/0006-hands-vault-and-login.md)
  - [ADR 0007: Hands structural classification and steering epoch (Proposed)](docs/adr/0007-hands-classification-and-steering.md)
