# ADR 0004: Single Wire Contract and Backward-Compatible Refusals

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

Nunchiro serves four client surfaces from one daemon: the CLI (`crates/nunchiro`), the React/Vite web UI (`web/`), the Tauri shell (`app/src-tauri`), and a planned local helper (`helper/`). Today `crates/nunchiro-core/src/api.rs` holds a single flat `Request` enum (235 variants), `docs/api/nunchiro-api.schema.json` is a single committed file read by seven code and test sites, and web/Tauri clients hand-write hundreds of `op: '...'` and `json!({"op": ...})` sites. Parallel feature branches collide on `api.rs` and the monolithic schema file, while client drift causes wire regressions.

## Decision

1. **Single wire source, no DTO layer:** Every type published in the IPC schema lives once in `nunchiro-wire` (today `crates/nunchiro-core/src/api.rs`). Do not introduce a parallel DTO layer or mechanical conversion wrappers for shared domain models (`Session`, `Task`, `Decision`, etc.). A second struct is permitted only for a recorded need: distinct input vs. output shapes, or fields that must never leave the daemon. Persisted-and-published types keep store compatibility fixtures beside IPC fixtures.
2. **Plain Rust domain sub-enums (no macro composition or `OUT_DIR` Rust codec):** As domains migrate out of the flat `Request` enum, each domain owns its `Request`/`Reply` sub-enum and co-located access rows in `nunchiro-wire/src/<domain>.rs`. Hand-written `Deserialize` preserves exact `serde::de::Error::unknown_variant(op, ALL_OPS)` error wording (verified by golden tests against existing remote-error classification sites) and passes a differential corpus covering all variants, nested envelopes, duplicate tags, malformed known operations, and three-state patch fields (`missing`, `null`, `value`).
3. **Sharded generated fragments, always-fresh assembly:**
   - TypeScript wire types generate per domain into `web/src/wire/<domain>.gen.ts` (never hand-edited).
   - JSON Schema commits per-domain fragments under `docs/api/schema/<domain>.json` in deterministic sorted order; the CLI and tests read an always-fresh assembly of those fragments so embedded CLI schemas never go stale, while a release bundler writes the single combined schema artifact.
   - Multi-branch conflict freedom is validated by a two-branch collision drill (two independent domain additions merged in both orders produce byte-identical schemas, CLI output, and clean TypeScript builds).
4. **Backward-compatible refusal wire format:**
   - `Response` remains `Result<Reply, String>` on every transport, and the error string preserves the exact `"<code>: <message>"` format (including existing prefixed refusals) so installed CLIs and cached pages never fail to decode or render `[object Object]`.
   - Structured refusal metadata (`refusal: { code, params }`) is emitted only as an optional sibling field on WebSocket frames, requiring no capability handshake on the one-request/one-reply Unix socket.
   - Refusal codes are domain-scoped enums in `nunchiro-wire/src/<domain>.rs`, not one monolithic global enum. Inside the core, `Refusal` accepts `From<String>` and `From<&str>` for incremental adoption.
   - Unknown refusal codes display their message cleanly and never imply retry or approval.
5. **Version skew forward compatibility:** Growing client-read enums (`Reply`, `OwnerAsk`, refusal codes) decode unrecognized variants into `Unknown { kind, raw }`, rendered as an unsupported item with identity preserved and mutating actions disabled. Wire writers remain backward-compatible with older installed CLIs.

## Consequences

- Parallel feature branches edit isolated per-domain wire modules and generated fragments instead of contending on one monolithic `api.rs` and one schema file.
- Hand-typed `op: '...'` literals in `web/src` and `json!({"op"` calls in `app/src-tauri` are frozen in `architecture/metrics.baseline` (`r5_web_op_literals`, `r5_tauri_json_op`) and shrink as generated wire types take over.
- Existing Unix socket peers and web clients continue operating without a breaking wire migration.
