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
   - The file is sealed with an HMAC over its body and the home's canonical path. The key and the newest revision live in a login Keychain item that only the hardened core executable reads. The core commits the new seal before publishing the file and accepts only an exact revision match. An interrupted update requires confirmation. Bundle IDs compare without ASCII case distinctions. Ambiguous duplicate decisions grant nothing. The core reads the key once, at its start, because the Keychain refuses a core whose file on disk was replaced by an update.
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

## Update: the stop floor (one gate)

Five review rounds found the same kind of defect each time: a stop, a revoke or the end of a lease was checked where a request came in, and a job that was already waiting, or a path that was added later, did not look again. Checks per path cannot be complete, so the rule moved to the two places that every job passes.

**The rule.** A job reaches the helper only while no stop of the owner covers it, what it was made under still stands, and the helper is new enough for it.

**Where it is enforced.**

- *Every job names its authority.* `hands::gate::Authority` has no default: `Owner`, `Reach` (Calendar, Reminders, Notes, Shortcuts), `AppView` (the owner looks at an app a chat has), `Lease`, `AnyLease`, `Op` (a held op, with or without the owner's Yes), `Asks` (a chat ahead of its lease card) and `Yes` (the owner's answer on a card). `Broker::run*` does not build without one.
- *One function decides.* `gate::refusal(home, authority)` reads the stops and the lease manager. The broker asks it, with the app ticket, the steering floor and the helper's protocol, in one function (`Broker::verdict`) at three moments: before anything starts the helper for the job, at the moment the helper takes the job from the queue, and, for a job that reads, again when its answer is back. A check at the request is only a faster no; no rule is enforced only there.
- *One table of jobs.* `gate::class` names every job with "reads or writes" and the oldest helper that may have it. A job it does not name is refused. A verb acts when `verbs::verb_act` says so, the same match that dispatches it. Callers no longer pass a protocol floor. Writes need the helper of protocol 7; so does the hotkey, every look into an app's windows, and every sign-in, fill, and saved sign-in job, so an older helper gets no lease and cannot hold `kill_switch_ready` at all.
- *The helper has one gate too.* `ActGate` holds one closed flag. Every write asks it right before it happens: an AX write through `writeOnce` (first, and again after the screen and owner checks), every other write (a calendar or reminder save, a shortcut run, a keychain save or delete, or a clipboard code copy) through `write`. The owner's stop is one function, `ActGate.stop`, under one deadline that starts at its first line: shut the gate in memory, then write the marker, then tell the core and clean up, and last wait for a write that still holds the gate.

**State, and what survives a crash.**

| State | Where | After a crash of the core |
|---|---|---|
| The owner's stops | `hands-stop.json`, written before the stop is told as done | Kept |
| A stop that is in force and not yet written | Memory. It is in force before the write starts | Lost, so it is never told as saved: the owner hears "not saved", and all of Hands is shut (`latch::Standing::Shut`) until a save works or the owner resumes. A look at the stops tries the save again, at most once a second |
| The helper's stop that the core did not hear | `hands-stop.<nonce>.marker`, one file for each stop, written after the helper's gate closed | Kept. While one waits, all of Hands is shut. The core removes exactly the markers it saw, by name |
| Leases, held ops, the armed hotkey, the queue | Memory | Lost. Nothing can act without them, and a restarted helper's first poll ends what is left |

A stop of everything that is saved shuts the owner's own requests and the bridges. A lease or a held op that exists under it was given by the owner's Yes after it, and counts. A stop that is not saved, or a marker that waits, shuts everything without exception.

**The defects, and what holds each now.**

| Defect | Why it cannot come back | Test |
|---|---|---|
| A stop that could not be written was told as saved, and other chats went on | `latch::set` returns the failure; the revoke and the stop of everything return it after everything ended; `Standing::Shut` | `a_stop_that_is_not_saved_is_told_and_shuts_hands_until_it_is_saved`, `a_stop_that_is_saved_later_stops_only_its_own_chat`, `a_stop_that_is_not_saved_shuts_everything_until_it_is_saved` |
| A job that waited in the queue reached the helper after its lease ended (revoke, time, helper restart) | The gate is asked when the helper takes the job, with the authority the job was made under | `no_job_reaches_the_helper_once_its_lease_is_over_or_a_stop_holds` (7 jobs, 5 rules, before and after) |
| The list of apps named an app whose lease ended while the helper had the question | A read's answer passes the gate again, and the list is cut to the live leases after the helper answered | `a_list_of_apps_names_none_whose_lease_ended_meanwhile` |
| An older helper could get a write | The floor comes from the table and not from the caller; a write never has a floor below 7 | `every_write_needs_the_helper_with_the_gate`, `the_job_table_floor_blocks_an_older_helper_and_routes_to_a_current_one` |
| A new job or a new write call forgets the rule | A job without a row is refused; a helper job without a row, and a helper write call without the gate, fail a test | `every_job_of_the_helper_is_in_the_table`, `every_write_call_of_the_helper_asks_its_gate` |
| A calendar, reminder or shortcut write could start in the helper after a stop | Those writes ask the closed flag; the stop closes it before anything else | Helper `--self-test`: "the stop order" and "a stop during the checks" |

`no_row_of_the_job_table_passes_the_gate_once_a_rule_holds` runs every job of the table (each row under the authority its caller gives it) against a stop of everything, a waiting marker, a stop that is not saved, a revoke, the end of the lease's time and an older helper, before and after. A cell that may pass has a written reason in the test: no lease is behind the job (the owner's own requests, the bridges, a chat ahead of its card); the owner's Yes on a card after a stop of everything; a held op after the owner's Yes, which counts beyond the lease's time (decision 3 above); and bridge reads, which any helper may do.

**What this replaced.** The per-path stop checks (`latch::refuse_all_stopped` and its callers in the vault, sign-in, first-use and approval paths), the callers' own "start the helper" calls, the protocol floor that each caller passed (`run_with_min_protocol`), three copies of the re-arm sequence, the picture job's own ticket check, and the helper's second kill flag.

**Lock order.** Broker, then lease manager, then the stops. Nothing that holds the lease manager's lock calls the broker.

## Update: runs and budgets in the same gate

Profiles, bots that start on their own and remembered buttons (decisions 5 and 6) added a fourth thing that can end: the run. It went into the gate and not into the paths.

**The rule, complete.** A job reaches the helper only while no stop of the owner covers it, what it was made under still stands, the run it belongs to is not over, and the helper is new enough for it.

- *The run is asked where the lease is asked.* `gate::refusal` asks `check_run` for every job of a chat (`Lease`, `AnyLease`, `Asks`), and a held op asks the same in `op_stands`. So an action that waited in the queue ends when the helper would take it, and not only a new request is refused. The owner's Yes on a card is not held back: it is the owner who goes on, and `owner_yes` opens the run again as attended while keeping the spent budget.
- *What a run has spent is the run's own record.* `Run::spent` holds, for each app, the actions left and the end of its time. `run_is_over` reads only that record and the ops that are set aside, never a lease. Esc, Pause, a revoke or an idle end removes the lease and changes nothing in the record, so a spent run stays over after "resume", and a budget is never given twice.
- *The Digest counts what left the core.* The broker marks a held op as sent in the same step in which it hands the action to the helper (`gate::sent`); an op that ended meanwhile is not handed over. Under the lease lock the broker checks the stop, lease, run and any sealed authority revision behind the ruling, then counts the dispatch once against its original log. Neither removal nor a later reply changes that count. An action that never reached the helper is never in the Digest, and one that reached it always is.
- *Pause closes the same gate.* Esc and Pause in the menu bar close the helper's one flag, in the order of the stop (`ActGate.closeAndLeave`): the gate closes in memory before the call returns, then the marker is written, then the core hears which chats stopped. The same 1.5 second watchdog ends the helper even if the disk or the core hangs. The helper of protocol 8 does this; `HANDS_ACT_PROTOCOL` is 8, so an older helper gets no write, no hotkey and no look into a window. The self-test has the order "gate closed, then marker" for Pause.
- *Stops ask the stops directly under the lease lock.* `autonomy::stopped` is called while the lease manager's lock is held, so it reads `latch::standing` and never the gate or the broker. The lock order above stays.

| State | Where | After a crash of the core |
|---|---|---|
| The run of a chat and what each app has spent in it | Memory, with the chat's seat, apart from its leases | Lost with the leases. No run is known then, so nothing starts without a card until the owner or a schedule begins a new run |
| Profiles, bots that may start, remembered buttons, the window text choice | The sealed authority file | Kept. A file that does not verify counts for nothing until the owner confirms it |

| Defect | Why it cannot come back | Test |
|---|---|---|
| Pause wrote the marker before the helper refused writes, and the helper lived on | One closed flag for Esc, Pause and the hotkey; each stop closes it before it writes the marker | Helper `--self-test`: `pause_closes_the_gate_then_writes_the_marker`, `pause_or_esc_ends_the_helper_at_once` |
| A queued action ran after its run was over | The run is part of the gate, asked at the hand-over | `a_queued_action_never_runs_after_the_run_is_over`, the `RunOver` column of `no_job_reaches_the_helper_once_its_stop_lease_run_or_protocol_says_no` |
| Esc and resume gave a spent run a new budget | The record of the run is not in the lease | `a_spent_run_stays_over_after_esc_and_resume` |
| The confirm page hid the window text choice it restored | The claim names every app whose window text the file opens | `the_owner_never_confirms_window_text_they_were_not_shown`, `mac_apps_confirm` |
| A revoke that named only a chat or only an app ended every lease | Half a pair is refused; no name at all still revokes everything | `a_revoke_that_names_half_a_lease_ends_nothing` |
| The Digest counted an action that never reached the helper, or missed one that did | "Sent" is set at the hand-over and nowhere else | `the_digest_counts_no_action_that_the_helper_never_got`, `the_digest_counts_an_action_that_the_helper_got` |

`no_job_reaches_the_helper_once_its_stop_lease_run_or_protocol_says_no` asks for every job as an agent or the window asks for it, against Esc, a stop of everything, a revoke, the end of the run and an older helper, before and after, and looks only at what the helper received. It prints the table; a cell that may pass names its reason.

**What this replaced.** The broker's fences (a second list of what was revoked, kept beside the leases), the run check at the lease request only, the helper's separate "ending" and "paused" flags, and the protocol constant in the verb path.
