# ADR 0007: Hands Structural Classification, Unified Steering Epoch, and Downgrade-Safe Cards

- **Status:** Proposed
- **Date:** 2026-12-16

## Context

In the initial Layer 2 Hands implementation, action safety classification split word heuristics between Swift (`helper/Sources/AXFacts.swift`) and Rust (`crates/nunchiro-safety`), treated any truncated window scan as payment context (`Pay`), and relied on English-centric harmless word lists. In everyday desktop workflows this caused frequent false payment walls (for example, on non-English apps, large Finder trees, or benign labels such as "Compress"), while unrelated UI text changes invalidated pending owner approvals and left no single clock tying owner messages, queued helper jobs, and open approval cards together.

Extending `OwnerAsk::Handoff.reason` (`HandoffReason`) with new variants would also break downgrade compatibility, because older builds reject the entire `queue.json` file when deserializing an unrecognized enum variant inside an existing card type.

## Decision

1. **Facts-in / decision-out pure Rust kernel (`nunchiro-safety`):**
   - `Nunchiro Hands.app` collects bounded, scoped Accessibility facts (target attributes, container scope, payment-field presence/Luhn detection, and window-remainder payment-field scan) without making policy decisions or maintaining duplicated keyword lists.
   - `crates/nunchiro-safety` (pure `#![no_std]` + `alloc`, zero I/O) is the sole authority mapping those facts to one of four outcomes: `Safe`, `Commit(kind, reason)`, `Pay`, or `Refuse`.
   - `truncated` alone is never promoted to `Pay`; an incomplete read without payment evidence becomes an explicit `Commit` ask (`PartialRead`) that surfaces the incomplete-read warning on the card and disables "remember this control".

2. **Words-only-raise-risk over structural `Safe`:**
   - Structural macOS Accessibility evidence (`AXRole`, `AXSubrole`, container semantics, unedited window close, real dialog cancel without commitment-cancelling nouns, verified read-only AppKit menu action identifiers/shortcuts, and safe single-line non-payment text entry) determines language-independent `Safe` actions.
   - Payment phrases and outward/destructive commit words in any supported language always override structural hints (blocking trojan controls such as an `AXTabButton` labeled "Pay" or "Delete").
   - A small closed per-locale table of normalized whole-label navigation controls supplements structure; unreviewed locales stay empty and fail closed to asking.
   - Per-app autonomy profiles (`Careful`, `Smooth`, and non-browser-only `Trusted App`) and optional remembered safe controls are re-checked by the kernel on every use and can never auto-run `Pay`, `Outward`, `Destructive`, `PartialRead`, or payment-form controls. `Trusted App` also asks before a local change in a popover, or beside a default button that sends or deletes.

3. **Unified `steering_epoch` and lease-generation `OpHold` binding:**
   - Every owner steering event (owner message, prompt, steer, interrupt, deny-with-note, Escape cancel, or takeover) advances a per-session `steering_epoch` bound together with session incarnation and core boot identity. A fire of a schedule advances it too, because the owner set that prompt. A message from another agent advances it too, but never lifts a stop of the owner. Core-generated internal sends do not advance the epoch.
   - Every snapshot is stamped with the active `steering_epoch`; any mutating verb referencing a snapshot from an older epoch returns `ref_stale`, preventing an in-flight model turn from acting across an owner redirection.
   - Agent-to-agent steers retire open `Step` / fill cards as `superseded` and drop unspent approvals.
   - Raising a `Step` card reserves a non-`Clone` `OpHold` bound to the active lease by its id. The hold outlives the lease timer until the card expires (so an owner's `Yes` can execute once off-lock without requiring an agent retry), while `LeaseRevoke`, `KillSwitch`, epoch advance, or policy change immediately voids the hold. Non-mutating reads, refusals, and cards do not consume lease op budget. `Scroll` still costs one op until the per-app profiles bring its own rate limit.
   - One app belongs to one chat at a time. A live lease or a running op of another chat refuses with `app_busy_by_other_chat`. An open card does not keep the app after its lease ended; its `Yes` takes the app again for its one op.
   - An owner `Stop`, `Escape`, or takeover also closes the session for acting verbs (the turn fence) until the next accepted owner prompt. A schedule does not lift it, because nobody took the stop back. Escape in an app and Pause in the menu bar are also saved on disk, so a core restart does not lift them. Both also end the helper at once, as the kill-switch does: nothing that waited or ran in it writes or moves the cursor after that, and the leases of the other chats end with it. The helper writes the kill-switch marker first, then tells the core which chats stopped, and exits. It takes the marker away only when the core answered within 1.5 seconds that it saved the stop of every chat; otherwise everything stays stopped. The core answers that only after the leases of every chat ended. The owner's `Yes` on a lease card that was asked for after the stop opens that one app again and no other. A stop or a takeover closes the lease cards that were already open. During a takeover the session cannot look at the app either.

   **Accepted trade-off: a message in the middle of a turn.** A message that reaches a working agent advances the epoch, so every earlier snapshot, open card, queued job, and unspent approval is void. It does not end the running turn. The same turn can take a fresh snapshot in the new epoch and act before the model reads the message, because the core cannot see which words a model has read. The limits of this gap are:
   - Every action that needs the owner still raises a card, and a card made before the message runs nothing.
   - Only actions the kernel classifies `Safe`, inside a live lease and its op budget, can run without a new answer.
   - `Stop`, `Escape`, and takeover have no such gap, because the turn fence refuses every acting verb until the owner speaks to the session again.
   A fence on every message was rejected: the core would have to guess when the agent has read the message, and a wrong guess leaves an agent that obeyed the owner unable to act.

4. **Downgrade-safe separate card `type` tags:**
   - `OwnerAsk::Handoff` keeps its existing `HandoffReason::Pay` contract unchanged so older releases never fail to parse `queue.json`.
   - New Hands handoff and credential-fill cards use independent top-level `OwnerAsk` variants with distinct `type` tags (`known_in_v010() == false`), allowing existing `partition_owner_cards` logic in older builds to preserve unknown cards safely without blocking queue load.

5. **Sealed owner decisions:**
   - `<home>/hands-apps.json` stays the plain allowlist. Everything that removes a question lives in `<home>/hands-authority.json`: the profile of each app, the bots that start in it without a card, the remembered controls, and where "Read window text" starts. The allowlist itself keeps one bit that only adds a question: the app was added in Settings with its text off, so the box stays off when the sealed file could not be written then. No grant, bot file, template, export, or remote machine carries any of it; a template or an export says only `hands = true`.
   - The file is sealed with an HMAC over its body and the home's canonical path. The key and the newest revision live in a login Keychain item that only the hardened core executable reads. The core reads the key once, at its start, because the Keychain refuses a core whose file on disk was replaced by an update.
   - When the key is missing or refused, the HMAC is wrong, the revision is old, the home moved or is a link, or another user or a second name reaches the file, every app reads as `Careful`, no bot starts on its own, and no control is remembered. The owner reads what the file says and confirms it in Settings, or starts over. Both delete the Keychain item and add a new one with a new key, so a planted item is never updated in place.
   - **What the seal stops, and what it does not.** The seal stops file edits: a changed file, an old copy put back, and a file from another home. The seal does NOT stop another program signed by the same team (`3HTF267XHK`): the Keychain lets such a program replace the item, and with its own key it can seal its own file. A program that runs as the owner and is signed by that team is inside the trust boundary of this design.

6. **Starting without a card, and runs nobody watches:**
   - A bot starts in an app without a card only from its own session, when its own Reach allows Mac apps and the owner set it to start there. A session it starts gets nothing from that. The lease is never above `Smooth`, a bot holds one such lease at a time, and a stop of the owner blocks it until the owner takes that stop back: with a `Yes` on a card, with Resume Hands, or, after Escape or Pause, with their next message. A request that was already on its way when the stop came gets no lease: the stop counts first, then the leases end, and the last look at the stop and the new lease happen under one lock. The same holds when the owner takes the app or the bot back, or changes anything else in the app list or these settings, after the bot's terms were read: the new lease is refused, and the bot asks again. A revoke of one lease also ends a lease that the same chat got for the same app while the revoke was on its way. The circuit breaker holds it at `Careful` for the rest of the run.
   - One run has one budget for each app. A run is one turn the owner asked for, or one fire of a schedule. A message from another agent, the core's own continuation, and `done` followed by `use` start no new run. Runs live in memory, so after a restart there is none until the owner or a schedule speaks.
   - In a run that a schedule started, an action that needs the owner, an app that only a card opens, or a spent budget (its actions or its time, also of an app whose lease went idle or was given back), gives every app back, writes a Digest row and refuses every further Mac app call of that run. No card waits for an owner who is not there.
   - The Digest row holds the bot, the apps, the times, the number of actions and how it ended. It holds no control label, window title, value, or picture.

## Consequences

- Classification logic lives in one auditable, pure Rust crate testable offline with multilingual and checkout corpora, eliminating Swift/Rust drift and false payment walls without relaxing any payment or destructive-action boundary.
- Owner redirections immediately supersede queued work, snapshots, and unspent approvals along one coherent epoch clock, while lease revocation cleanly cancels held approvals.
- Upgrading and downgrading across releases preserves `queue.json` integrity with zero schema breakage.
