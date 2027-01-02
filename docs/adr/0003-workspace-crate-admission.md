# ADR 0003: Workspace Crate Admission and Core Layering

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

`crates/nunchiro-core` currently holds 97 top-level production modules spanning OS primitives, wire protocol types, safety gates, domain stores, session registry state, and IPC transports. Splitting crates prematurely along entangled cycles creates build overhead and artificial traits without security or velocity gains; leaving everything in one crate prevents Cargo from proving that safety decisions cannot touch I/O or memory state and forces secondary clients (`app/src-tauri`, planned `helper/`) to duplicate wire logic.

## Decision

### Target 5-Crate Runtime Workspace Map

```text
nunchiro-vocab
  ├── nunchiro-wire      (depends on: vocab, serde, serde_json)
  └── nunchiro-safety    (depends on: vocab, std only)
        └── nunchiro-core (depends on: vocab, wire, safety)
              └── nunchiro (CLI, serve entry, MCP)
```

- **`nunchiro-vocab`:** Serde-only closed vocabulary types (`AgentKind`, `SessionState`, `PermissionChoice`, IDs, caller classes, `Access` types, `Place`/`Seat` views, `Refusal` value, `normalize_host`). No filesystem, process, network, or clock access.
- **`nunchiro-wire`:** Independent of `nunchiro-safety`. Holds per-domain `Request`/`Reply` enums, access rows beside variants, domain refusal codes, `Envelope`, and `Unknown { kind, raw }`. Schema derivation (`schemars`) lives strictly behind an off-by-default `schema` feature enabled only by tests, so release binaries link no schema crate.
- **`nunchiro-safety`:** Independent of `nunchiro-wire` (so adding a request does not rebuild the safety kernel). Holds **pure decisions only**: `fn(facts) -> Result<Permit, Refusal>`, `authorize() -> Authorized<R>`, and non-`Clone`, non-`Deserialize`, target-bound consuming permits with private constructors. Uses `std` (needed for `Path`, `Component`, `OsStr`) bounded by `#![forbid(unsafe_code)]`, Clippy `disallowed_methods`/`disallowed_types` banning `std::fs`, `std::process`, `std::net`, `std::env`, `SystemTime::now`, and `Instant::now`, plus a resolved dependency-closure allow list. I/O loaders (grant files, canonicalization, sandbox setup) stay in `nunchiro-core` as audited adapters.
- **Separate client workspaces:** `app/src-tauri` and `helper/` consume `nunchiro-vocab`, `nunchiro-wire`, and (for `app/src-tauri`) `nunchiro-safety` via path dependencies only, preserving [ADR 0001](0001-founding-decisions.md).

### Crate Admission Rule & Budgets

- **Zero new third-party runtime crates** without an explicit ADR amendment.
- **Hard ceiling:** at most **9** workspace crates while total codebase size is below 600k LOC.
- **Admission gate:** Any additional crate beyond the five above requires:
  1. Blocking upward edges to the candidate reach **0** in `architecture/back-edges.baseline` and same-layer cycles are checked at extraction time, AND
  2. At least one concrete justification: (a) a security absence that only a Cargo dependency boundary proves, (b) a second client workspace sharing those types, or (c) a measured build-time improvement.

### Amendment 2027-01-02: `nunchiro-store` with `rusqlite`

Tasks, Board, plans and packages move from separate JSON files into one SQLite database, so that one change with all its parts is saved together or not at all, with a numbered history.

- **Sixth crate, `nunchiro-store` (depends on: serde, serde_json, libc, sha2, rusqlite, flate2; no workspace crate):** the engine (tables, one save, log limit, last saved state in memory), the import of the old files with its check, and the copies with the way back from one. It knows the lists of these files, but no type of a task. It has no upward edge, because it is new code. Justification (a): its save lock must be the last lock, and the Cargo border proves that it can take no lock of the core. Its tests also build without `nunchiro-core`.
- **One new third-party runtime crate, `rusqlite` (MIT), without default features and with `bundled`:** it compiles SQLite (public domain) into the program, so each Mac runs the tested version. Not `sqlx` or `diesel`: they bring an async runtime or a second schema language for a few fixed statements.
- **`flate2` (MIT OR Apache-2.0), with its default backend in Rust:** it packs the hourly and daily copies of the database, and the checksum of the format finds a damaged copy. The app shell already ships it. A copy is made with the backup call of SQLite (feature `backup` of `rusqlite`).
- `nunchiro-core` takes the dependency only with the change that first calls it.

### Internal Layers & Single `Mutex<Sessions>`

Inside `crates/nunchiro-core/src/`, modules follow five designed layers enforced by `scripts/arch-edges.py` against `architecture/layers.toml`:

- **L5 (`transports`):** `http`, `server` — transport framing only; must not route on `Request` variants.
- **L4 (`dispatch`):** target layer for request authorization and lock-typed dispatch (`Authorized<Request>` -> off-lock or locked handler).
- **L3 (`registry`):** `sessions` — entries, PTY ownership, and delivery state machine under one `Mutex<Sessions>`.
- **L2 (`domains`):** domain stores, wire/API modules, safety adapters — facts down, effects up; no new imports into `L3`.
- **L1 (`platform`):** OS/storage/PTY/holder primitives (`store`, `process`, `dirfd`, `peer`, `logs`, `pty`, `holder`, `proc_id`, `identity`, `login_path`, `user_env`, `opener`, `keep_awake`, `stop`, `replay`, `scrollback`, `governor`, `start_secrets`).

`Sessions` remains protected by a single `Mutex<Sessions>` (required for atomic multi-entry checks and rollback-on-save transactions). Lock sharding or background persistence is forbidden without measured lock-contention data. Off-lock effects carry a session incarnation and request ID so stale completions never mutate a restarted session or replay an uncertain send.

## Consequences

- Cargo dependency borders enforce closed vocabulary types and pure safety decisions without breaking `Path` handling or introducing an I/O helper crate beneath the safety kernel.
- Existing back edges are frozen per directed pair in `architecture/back-edges.baseline` and burned down incrementally before any new crate is admitted.
