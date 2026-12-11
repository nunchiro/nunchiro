# ADR 0002: Default-Deny Request Access

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

Request authorization in `nunchiro-core` currently spans multiple hand-maintained allow and deny lists across `sessions/agent_calls.rs`, `http/browser.rs`, `sessions.rs` (idle-read variants), and `server/cadence.rs` (`holds_active`), alongside wildcard arms that implicitly allow unlisted operations. When a new `Request` variant is added, forgetting to update one of those lists can silently expose a privileged operation to session agents, scoped tokens, remote callers, or forwarded envelopes.

At the same time, [ADR 0001](0001-founding-decisions.md) guarantees that existing local-agent workspace commands continue to work without breaking installed workflows.

## Decision

1. **Exhaustive default-deny classification:** Every `Request` variant must be classified in an exhaustive `match` with no `_` wildcard arm. The `Access` policy type in `nunchiro-vocab` does not implement `Default`.
2. **Existing verdicts preserved as explicit data:** Every current allow/deny verdict is transcribed verbatim into explicit access rows before cutting over authority, so existing agent command rights stay intact as auditable data while every **future** variant defaults to human-only (`HUMAN_ONLY` scaffold: `LocalOnly`, `Token::Never`, agent/phone/peer denied) until an explicit row grants access.
3. **Complete static policy columns:** Each access row encodes every static authorization and routing fact in one place:
   - `agent`: session-agent caller policy
   - `token`: scoped token caller policy
   - `phone`: remote phone scope policy
   - `home_locked`: behavior when Home lock is active
   - `peer_machine`: peer-machine forwarding policy
   - `route`: local vs. forwardable routing class
   - `lock`: whether execution requires the registry lock or runs off-lock
   - `idle_read`: whether the request counts as a non-mutating idle read
   - `holds_active`: whether the request keeps session cadence active
   - `response_filter`: whether reply payloads must be filtered for the caller class
4. **Recursive authorization of nested envelopes:** Any request carrying a nested `Box<Request>` (such as forwarded or wrapped requests) must authorize the inner request under the effective caller class before execution.
5. **Strangler cutover with differential proof:**
   - First, capture a corpus covering every `Request` variant plus dynamic cases (token revocation, nested forwarding, filtered list results, payload scoping) through both Unix-socket and HTTP/WebSocket transports.
   - Second, introduce the exhaustive table in **shadow mode** where legacy lists still decide and any mismatch fails tests.
   - Third, switch authority to the table in an isolated, reversible cutover commit and delete the legacy lists (`request_allowed` and the scattered variant lists) once shadow and differential suites pass.
6. **Snapshot and change-control guard:** A committed snapshot (`docs/api/access/<domain>.snap`) records the effective access table in sorted order; any change to `nunchiro-safety`, access types in `nunchiro-vocab`, or a snapshot row beyond adding a refuse-all row requires elevated security sign-off.

## Honest Limits of Compile-Time Proof

Exhaustive matching guarantees that no `Request` variant lacks a classification, and a pure `nunchiro-safety` crate guarantees decision logic cannot read memory files or `Sessions`. The compiler alone cannot prove that `nunchiro-core` passes truthful runtime facts into `authorize()`. We mitigate this with closed fact types in `nunchiro-vocab`, audited single-file fact loaders, differential tests that vary memory content while keeping caller authority fixed, and incarnation/revocation checks at the commit point.

## Consequences

- Adding a new `Request` variant without classifying its caller access becomes a compile error.
- Adding a new caller class in `nunchiro-vocab` forces an explicit decision for every existing variant at compile time.
- Transport modules (`server/`, `http/`) stop duplicating per-variant permission checks and delegate to a single `authorize() -> Authorized<R>` gate.
