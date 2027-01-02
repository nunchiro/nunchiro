// Mirrors crates/nunchiro-core/src/api.rs and queue/mod.rs (serde shapes).
import type { Key } from './i18n';
import type { VerifiedPlace } from './wire/hands.gen';
import type { InstallAsk } from './bots/templateTypes';
import type { HandsProfile } from './wire/hands.gen';
export * from './bots/templateTypes';
export type AgentKind = 'claude' | 'codex' | 'shell' | 'acp';
export type SessionState = 'running' | 'failed' | 'exited' | 'resumable' | 'closed';
export type DecisionKind = 'permission' | 'question' | 'dialog' | 'background' | 'stale' | 'board' | 'owner'; // v1a-23: owner

export interface Choice {
  label: string;
  keys: string[];
  changes_settings: boolean;
}

export interface Decision {
  id: string;
  peer?: { machine: string; offline: boolean };
  session_id: string;
  scope: string;
  kind: DecisionKind;
  text: string;
  choices: Choice[];
  observed_at: number;
  actionable: boolean;
  // Ticket 1193: who saw it (`screen`, `hook`, ...); a screen-only item is one wait per session (queue/notify.tsx openWait).
  sources?: string[];
  // v1b-32: false with `actionable` false is a card shown beside another request still pending, not a restored item.
  reconciled?: boolean;
  // v1b-18: set on kind `board` items, which come from the snapshot's `board_decisions`, not a session.
  board?: BoardDecision;
  // v1a-23: set on kind `owner` items (the snapshot's `owner_decisions`): a human action a session asked for.
  owner?: OwnerAsk;
  // What outside content the asking session read before this card (`Sessions::read_outside`): every card says it.
  after_reading?: 'tool' | 'web' | 'mail';
}

// v1a-23: crates/nunchiro-core/src/queue/mod.rs `OwnerAsk`. A widget is approved in the permission sheet; an
// integration source or the verified-yes option with `allow_once`; `deny` dismisses.
export type OwnerAsk =
  | { type: 'approval'; subject: 'widget' | 'source'; name: string; level: 'read' | 'act'; hash: string }
  | { type: 'permission_answers'; project: string }
  | { type: 'lead_accounts' } // owner 2026-11-25: "Leads may use any of my accounts", asked by a session
  | { type: 'seal_agent_browser' }
  // Ticket 259: a new worktree's repo setup script (`orca.yaml`) waits for approval in the setup sheet.
  | { type: 'setup'; path: string; hash: string }
  // Needs 225: an agent's ask to use one Codex reset ticket; `folder` null is "Your own". Allow or Deny, window only.
  | { type: 'codex_reset'; folder: string | null; account: string; reason: string }
  // Ticket 990 slice h: a lead asks to merge a reviewed task; each of `learned` may be kept as a note first: those on the
  // task (an older core's, at most two), then the newest two that wait, as they are now.
  | { type: 'merge'; task: string; title: string; place: string; revision: string; learned?: Lesson[]; reason?: string }
  // A bot offers the user a new bot; `place` is where it was offered.
  | { type: 'bot'; name: string; job: string; why: string; from: string; place: string }
  // A bot proposes a custom portrait (staged image or closed drawn words) for a bot.
  | InstallAsk
  | { type: 'face_offer'; bot: string; bot_name: string; from: string; place: string; stage?: string; sha256?: string; accent?: string; extra?: string }
  /** A project lead's proposed trigger (the core's `OwnerAsk::Trigger`): only the yes adds it, asking first. */
  | { type: 'trigger'; name: string; on: 'cli' | 'github'; github?: { repo: string; event: string; label?: string }; run: { kind: string; project: string; label: string; task?: string }; line: string; place: string }
  // Home view change 4: the Home lead (`from`) asks to give the lead (teammate id) of `place` a goal; Send or Not now.
  | { type: 'goal'; place: string; lead: string; from: string; text: string }
  | { type: 'session_close'; from?: string; target: string; label: string; place: string; why: string } // ticket 1113
  // A goal run with no judge: the coordinator said done; only the user's yes ends the run.
  | { type: 'goal_end'; place: string; goal: string; at: number; started?: number }
  // Lead structure stage 1: the place's playbook.toml changed outside Settings; the old rules hold until the yes.
  // `full`: every change, full values; `cut`: `changes` hides or cuts some, so Apply waits for Review all changes.
  | { type: 'playbook'; place: string; text: string; hash?: string; changes: string; full?: string[]; cut?: boolean; unreadable?: boolean }
  // Project notes: the coordinator's roadmap (Write it or Not now), and design first's one question at a time.
  | { type: 'roadmap'; place: string; text: string }
  | { type: 'design'; place: string; question: string; options: string[] }
  // `nunchiro task ask`: an agent's question on a task, answered in the chat (an option by index, or the owner's words).
  | { type: 'item_ask'; task: string; title: string; place: string; ask_id: string; text: string; options?: string[]; by: string }
  // Ticket 1004: the core's own card for a stalled task (two check-ins of its seats with nothing moved, or the same
  // error three times). `seat` is the name of the seat that checked in last (`session_id` its session); deny dismisses.
  | { type: 'stall'; task: string; title: string; place: string; seat: string; error?: string }
  // Ticket 1005: the core's own card for teammate `teammate`'s memory `file` (MEMORY.md or the shared USER.md), past the
  // 6 KB its brief quotes; `name` is the teammate's name. allow_once asks the seat to tidy it, deny dismisses.
  | { type: 'tidy'; teammate: string; name: string; file: string; place: string }
  // Night tidy (team/memory/tidy.rs): the bots whose tidy or proposals wait; the lines come from `memory_tidy`.
  | { type: 'night_tidy'; bots: string[]; place: string }
  // Made by the window from the snapshot's `lesson_weeks` (notes/weeks.ts), never sent by the core as an owner item.
  | { type: 'lessons'; place: string }
  // Ticket 993: a lead proposes a schedule (`change` add) or a change to one (`id`); `run` and `when` are the schedule's
  // (schedule/mod.rs `Run`, `When`), `line` the core's one sentence of them. Nothing is stored before the yes.
  // Eighth look (Home S2-B): `failed` is a run of schedule `id` that failed or could not start, with the core's `reason`;
  // allow_once runs it again now, deny dismisses the card.
  | { type: 'schedule'; change: 'add' | 'pause' | 'resume' | 'remove' | 'failed' | 'trigger'; id?: string; reason?: string; run: { kind: string; project: string; label: string; task?: string; teammate?: string; level?: 'light' | 'standard' | 'deep' }; when: { at: string; daily: boolean; days?: number[] }; place: string; line: string }
  // Ticket 1002 lane 2: the Home lead (`from`) stages one outward tool call (`tool`, every `args` key shown on the card).
  // allow_once starts its 10 s undo (`yes_at`, ms); deny then is Undo, before it Discard; choose 1 opens it by hand.
  | { type: 'outward'; tool: string; args: Record<string, unknown>; source?: string; new_domains?: string[]; from: string; hash: string; yes_at?: number; lines?: OutboxLine[]; effect?: OutboxEffect }
  // Ticket 1003: a card about one open loop (crates/nunchiro-core/src/loops.rs `Row`). `add`: the Home lead (`from`) asks
  // to keep `row` (nothing is kept before allow_once). `close`: it says the row is done (`why`). `overdue`: the core's own
  // card for a row past its due date; allow_once closes the row, deny keeps it open and dismisses the card.
  | { type: 'loop'; change: 'add' | 'close' | 'overdue'; row: OpenLoop; from?: string; why?: string }
  // Managed skill diff proposal or measured-regression revert card (`team/skills.rs`).
  | { type: 'skill_install'; name: string; source: string; findings: ('script'|'network'|'environment'|'shell')[]; expected:string; ceiling:'read_only_no_outbound' }
  | { type: 'config_change'; before:import('./wire/library').Style; after:import('./wire/library').Style; why:string; expected:string; model_adopt?: { role: string; harness: string; before_model?: string; model: string } }
  | { type: 'skill_diff'; name: string; base?: string; next?: string; hunks: string[]; item?: string; outside?: boolean; revert?: boolean; staged?: string }
  // Witnessed Step (crates/nunchiro-core/src/browser/step.rs or hands/step.rs): the app or helper saw that `verb`
  // commits and pressed nothing. `hands` is set for witnessed Mac-app Hands Steps.
  | { type: 'step'; space: string; verb: StepVerb; label: string; fields?: { label: string; value: string }[]; url: string; shot: string; state: string; note?: string; hands?: HandsStepWitness }
  // A Lease: non-commit acting on `host` (or a Mac app when `hands` is set); the card says the core's sentence.
  | { type: 'lease'; space: string; host: string; note?: string; hands?: HandsLeaseTarget }
  // The owner's hand is on the real page or Mac app (`reason` pay): no yes exists; `link` is bare https for browser.
  | { type: 'handoff'; space: string; reason: 'pay'; label: string; host: string; link?: string; hands?: HandsLeaseTarget }
  // The owner does one thing by hand in a Mac app (hands/SignInCard.tsx): `place` is what Nunchiro read, `note` the agent's line.
  | { type: 'hands_handoff'; space: string; kind: string; place: VerifiedPlace; note?: string }
  // A saved password or a one-time code for one field of a Mac app (hands/FillCard.tsx): `field` is the app's own name for
  // it, `plain` a field that shows its text, `note` the agent's line.
  | { type: 'hands_fill'; space: string; kind: 'password' | 'code'; place: VerifiedPlace; field?: string; plain?: boolean; state: string; note?: string }
  // A project lead proposes a machine policy change (`nunchiro machines propose`); nothing is written until Allow.
  | { type: 'machine_policy'; target: { kind: 'this_mac' } | { kind: 'alias'; alias: string }; patch: Record<string, unknown>; reason: string; summary: string; from: string; place: string }
  // An outward action whose result the core never saw: a yes says that it happened, a no that it did not. `at`: sent off.
  | { type: 'effect_unknown'; effect_id: string; op: string; target: string; at: number };

/** The verb a Step card would run once (crates/nunchiro-core/src/browser/mod.rs `Verb`). */
export type StepVerb = { verb: 'click'; index: number } | { verb: 'press'; key: string } | { verb: 'snapshot'; full?: boolean; tree?: boolean };

/** Mac-app target metadata attached to Hands Lease and Pay Handoff cards (`hands/step.rs`). */
export interface HandsLeaseTarget {
  bundle_id: string;
  team_id: string;
  app_name?: string;
  /** Who signed the app, as macOS read it. */
  maker?: string;
  /** The app is not in the Mac apps list yet: the yes adds it. */
  first_use?: boolean;
  electron?: boolean;
  /** An app that holds personal data (mail, notes, photos). */
  personal?: boolean;
  /** How the "Read window text" box starts: off after the chat read the web or mail. */
  wants_read?: boolean;
  /** How far the app's setting lets the chat go; absent: Careful. */
  profile?: HandsProfile;
}

/** Witnessed Mac-app element/menu metadata attached to Hands commit Step cards (`hands/step.rs`). */
export interface HandsStepWitness {
  bundle_id: string;
  team_id: string;
  app_name?: string;
  window_title?: string;
  snapshot_id?: string;
  verb: Record<string, unknown>;
  verb_summary: string;
  role?: string;
  identifier?: string;
  frame_hash?: string;
  /** The owner may say that this button asks no more. */
  can_remember?: boolean;
}

/** Structured display line on an Outbox card (crates/nunchiro-core/src/outbox.rs `Line`). */
export interface OutboxLine {
  label: string;
  value: string;
}

/** Reversibility metadata on an Outbox card (crates/nunchiro-core/src/outbox.rs `Reversible`). */
export type OutboxReversible = 'Yes' | 'No' | { Undo: number };

/** Structured effect metadata on an Outbox card (crates/nunchiro-core/src/outbox.rs `Effect`). */
export interface OutboxEffect {
  target: string;
  reversible: OutboxReversible;
  money?: [number, string];
}

/** crates/nunchiro-core/src/loops.rs `Row`: a promise the user made or something the user waits for; `due` is YYYY-MM-DD. */
export interface OpenLoop {
  id: string;
  kind: 'promise' | 'waiting';
  who: string;
  what: string;
  due?: string;
  source: string;
}

/** crates/nunchiro-core/src/ledger.rs `Lesson`: one line a seat proposes on its task; `at` in ms. */
export interface Lesson {
  /** Of a lesson that waits; one that stands on its task has none. */
  id?: string;
  text: string;
  name: string;
  role: string;
  cites?: string;
  at: number;
}

// v1b-18: crates/nunchiro-core/src/board/decisions.rs. Answered with `board_resolve` (identity + updated_at).
export interface BoardDecision {
  identity: string;
  source: 'manual' | 'integration' | 'item';
  source_name?: string;
  id: string;
  title: string;
  question: string;
  project: string | null;
  url: string | null;
  column: string;
  updated_at: number;
}

export interface Attention {
  working: boolean;
  waiting: boolean;
  stale: boolean;
  failed: boolean;
  last_activity: number;
  /** When the current turn began (ms); 0 or absent from an older core. */
  working_since?: number;
  observer_error?: string | null;
  /** Look 1117 v12 B N11-S2-3: the turn blocks in `agent ask --wait` on its open ask (sessions/room.rs `asks_waiting`). */
  asking?: boolean;
  /** At rest while a descendant works or waits for a person (core `child_waits.rs`). Absent while false. */
  waiting_for_children?: boolean;
  /** v19-Q9-cx: the agent does not read its terminal; the last write to it was refused (pty.rs `input_blocked`). */
  input_blocked?: boolean;
  /** Ticket 1191: the agent process makes no progress (it is stopped), so the seat is stuck, not idle (sessions/seats.rs `seat_stuck`). */
  stuck?: boolean;
  /** Its `Bash` call waits for the Mac (governor.rs): its place in line, 1 next. Absent while it does not wait. */
  mac_wait?: number;
  /** Compaction is in progress (`PreCompact` until `PostCompact` / `SessionStart` compact). Absent while false. */
  compacting?: boolean;
  /** Concise live working activity (`Tool: summary`, <= 80 chars) from `PreToolUse`; absent while idle/unset. */
  activity?: string;
}

/** The keys `Session.by_machine` may file this machine under, whatever the window's language: wire values, never shown. */
export const LOCAL_KEYS: readonly string[] = ['This Mac', 'this-mac', ''];

/** Summary count of live descendants (child seats at any depth and running provider-native subagents). */
export interface ChildCounts {
  running: number;
  needs_you: number;
  failed: number;
}

/** UX-MID-01: model/effort switch queued during a turn, applying, or failed (api.rs `PendingSwitch`). */
export interface PendingSwitch {
  model?: string | null;
  effort?: string | null;
  state: string;
  error?: string | null;
  at: number;
}

export interface Session {
  side_chat?: boolean;
  side_parent?: string;
  side_split?: string;
  /** The core's summary count of a session's live descendants; absent when zero or on an older core. */
  children?: ChildCounts;
  /** Per-machine breakdown of `children`, keyed by machine alias (local label for This Mac). */
  by_machine?: Record<string, ChildCounts>;
  id: string;
  kind: AgentKind;
  project: string;
  /** The main checkout `project` is a linked git worktree of (api.rs `repo`): where the tree draws it (tree.ts `homeOf`). */
  repo?: string;
  /** This window's own (tree/joinRepos.ts): the folder here that the owner linked to this other Mac's session's project. */
  joined?: string;
  /** As `joined`: its folder has the path of one here that is linked to another folder there, so its block is its own. */
  apart?: true;
  cwd: string;
  label: string;
  /** Ticket 1017: `label` came from the first message, not the user (api.rs `auto_label`). */
  auto_label?: boolean;
  state: SessionState;
  /** Ticket 1013 F6: a command closed it (api.rs `closed_by_command`); its tab goes at once. */
  closed_by_command?: boolean;
  agent_session_id?: string | null;
  /** Prior agent conversation ids detached by in-session `/clear` or `/compact` adoption. */
  prior_agent_session_ids?: string[];
  agent_version: string | null;
  untested: boolean;
  pid: number | null;
  attention: Attention;
  /** Finished turns (api.rs `completion_seq`); 0 before the agent's first reply. */
  completion_seq?: number;
  pending: Decision[];
  /** V2-1b: after a core restart, this session's holder speaks another protocol; its agent keeps running. */
  holder_status?: 'needs_restart' | 'update_nunchiro';
  /** V2-2b: the account this agent runs on, fixed at start; absent = "Your own". */
  config_dir?: string;
  account?: string;
  /** V2-4a: the `agents.toml` entry an `acp` session runs. */
  acp_agent?: string | null;
  /** V2-5b: why this session failed (crates/nunchiro-core/src/problems.rs); absent when nothing is wrong. */
  problem?: Problem;
  /** V2-5b: started by "Start without Nunchiro hooks". */
  without_hooks?: boolean;
  /** Ticket 322: a login or logout tab the core itself started for an account; filed on Settings > Accounts, not in the tree. */
  account_tab?: boolean;
  /** Runs with the Home seat lock (api.rs `home_lock`); absent when not locked. */
  home_lock?: boolean;
  /** The run started read-only (api.rs `read_only`); absent on a writer. */
  read_only?: boolean;
  /** Started without owner MCP servers (`no_mcp` in api.rs); absent when false. */
  no_mcp?: boolean;
  /** Resolved read-only MCP/skill grants snapshot recorded at launch (api.rs `effective_grants`). */
  readonly effective_grants?: {
    readonly mcp_servers: readonly string[];
    readonly skills: readonly string[];
    readonly native_mcp: 'inherit' | 'off';
    readonly home_connectors: boolean;
  };
  /** Governing bot id persisted across child/failover/handoff/restart continuations (api.rs `grants_bot`). */
  readonly grants_bot?: string;
  /** Placement provenance captured when a session is placed by a non-default rule (api.rs `placed_by`). */
  readonly placed_by?: {
    readonly rule: string;
    readonly reason?: string;
  };
  /** v1b-11: the folder's state when the session started (api.rs `start_commit`, diff/mod.rs `Base`); absent on old rows.
   *  Look 1117 v7 (S2-3): `not_git` is a folder under no repository: it has no checkout, so no "main" is shown for it. */
  start_commit?: { kind: 'commit' | 'no_commits' | 'not_git' };
  /** CHAT-PERMCHIP: Claude's permission mode as the footer on its screen shows it; absent when unknown. */
  permission_mode?: string;
  /** Canonical 5 permission mode derived by core (`caps::canonical`), snapshot-only. */
  canonical_mode?: CanonicalMode;
  /** CHAT-MODELIST (ticket 285): what the mode list may offer a Claude session and how a walk to a picked mode stands
   * (crates/nunchiro-core/src/api.rs `ModeState`); absent for other kinds. */
  mode_state?: ModeState;
  /** W35 picker: Claude's fast mode (its ↯ read per snapshot) and ultracode (known when Nunchiro set it); absent: unknown. */
  modes?: {
    fast?: boolean;
    ultracode?: boolean;
    note?: string;
    /** Ticket 1010: Claude's own sentence when it turned fast mode off for the account. */
    fast_note?: string;
    /** Ticket 1010: fast mode is on but paused (Claude dims its ↯): its notice's words and end (epoch seconds), when read. */
    fast_cooldown?: { text?: string; until?: number };
  };
  /** v1a-06: the machine of a remote session; absent for this Mac. */
  machine?: string;
  /** Ticket 286: the agent quit and left its shell, still `running` for the user's terminal keys. */
  agent_ended?: boolean;
  /** Ticket 621: when the row went Closed (epoch ms, api.rs `closed_at`); absent on rows closed before it and on ended ones. */
  closed_at?: number;
  /** Ticket 1025: when this run started (epoch ms, api.rs `started_at`); absent on rows started before it. */
  started_at?: number;
  /** Lane w59: when this run ended (epoch ms, api.rs `ended_at`), stamped by the core that saw it end; absent on a run a
   *  close ended (`closed_at`) and on rows that ended before the core kept it. */
  ended_at?: number;
  /** Ticket 372: the usage limit a live session's screen shows while its reset is ahead (`resets` as the agent printed it,
   * `until` in epoch seconds), and whether the owner armed one resume at it. */
  limit?: { resets: string; until: number; armed?: boolean };
  /** Ticket 571: the session that started this one (its lead); absent for a root session. */
  parent?: string;
  /** Ticket 990: the teammate (Settings > Team) whose seat this session is; absent for any other session. */
  teammate?: string;
  /** SHA-256 of the portrait of the bot whose seat this is, on a linked Mac's row; an older Mac sends none. */
  bot_face?: string;
  /** Display only, scoped to the session’s own machine. */
  project_lead?: 'current' | 'former';
  /** Look 1117 v10 N10-S2-3: the ids of the runs a resumed run continues (their rows are gone; the room still names them). */
  resumed_from?: string[];
  /** The folders the owner gave the Assistant's run in a window message (read and write for this conversation). */
  folders?: string[];
  /** Ticket 992: the level the seat was started at; absent on a seat with a custom model and on any other session. */
  level?: 'light' | 'standard' | 'deep';
  /** Look 1117 v13 Home S3-5: an ended local session whose folder is no longer on disk (api.rs `folder_gone`). */
  folder_gone?: boolean;
  /** Look 1117 v10 N10-S3-3: an ended session's ask that ended with it unanswered, in its first words (api.rs `ended_ask`). */
  ended_ask?: string;
  /** The core's send queue (api.rs `send_queue`): rows not delivered yet, by any sender. */
  send_queue?: SendRow[];
  /** True while a newly started/restarted session is still starting up (api.rs `starting`). */
  starting?: boolean;
  /** True while a newly started/restarted Codex session waits out start prompts (api.rs `start_held`). */
  start_held?: boolean;
  /** Why each queued row waits, by send id (api.rs `send_waits`, snapshot only). */
  send_waits?: Record<string, string>;
  /** UX-MID-01: pending mid-turn model/effort switch (api.rs `pending_switch`, snapshot only). */
  pending_switch?: PendingSwitch | null;
  /** The agent's input box is on a current screen and nothing asks (api.rs `at_box`, snapshot only). */
  at_box?: boolean;
  /** Words the core took out of the agent's box for this composer (api.rs `draft_home`); answered with `draft_taken`. */
  draft_home?: { words: string; at: number };
  /** Another sender's message sits in the agent's box waiting for its Enter (api.rs `take_back`): ⌘Z takes it back. */
  take_back?: boolean;
  /** The coordinator's turnover this session shows (team/turnover.rs `Turnover`, snapshot only). */
  turnover?: Turnover;
  /** Design first (project_notes.rs): this coordinator heard "design it with me first"; no seat starts until the user approves. */
  design_first?: boolean;
}
/** team/turnover.rs `Turnover`: the old session was asked for its handoff note, its check failed, or (on the new session)
 *  it took over. Times in ms. */
export type Turnover =
  | { state: 'asking'; turn: number; asked: number }
  | { state: 'held'; turn: number; asked: number }
  | { state: 'start_failed'; turn: number; asked: number; at: number; reason: string; anyway: boolean }
  | { state: 'failed'; turn: number; asked: number; at: number; written: number | null; missing: string[]; note: string }
  | { state: 'took_over'; turn: number; anyway: boolean; note: string; notes_started?: boolean };
/** One row of a session's send queue or log (delivery.rs `Send`). `sender` is `user`, a session id, `core` or `widget:<name>`. */
export type SendRow = { id: string; sender: string; at: number; content: string; status: string; submit?: boolean; settle?: string | null; replaced?: { plugin: string; original: string } };
/** The session's folder was under no git repository when it started (the core's `start_commit`), or is gone from disk
 *  (look 1117 v13 Home S3-5: a removed project folder read "harbor / main"): it has no checkout to name. */
export const noCheckout = (s: Session) => s.start_commit?.kind === 'not_git' || !!s.folder_gone;

/** Canonical 5 permission modes shared across Claude, Codex, and Antigravity / ACP (core `caps::canonical()`). */
export type CanonicalMode = 'manual' | 'accept-edits' | 'plan' | 'auto' | 'full-access';
export interface RuntimeModeSpec {
  supported: boolean;
  native?: string;
  native_detail?: string;
}
export interface CanonicalModeInfo {
  id: CanonicalMode;
  label: string;
  subtitle?: string;
  home_note?: string;
  claude: RuntimeModeSpec;
  codex: RuntimeModeSpec;
  acp: RuntimeModeSpec;
}

/** `unavailable`: Claude's Shift+Tab cycle has no Full access for this session; `available`: pickable;
 * `disabled`: Claude's own settings turn it off; `needs_setting`: the stored choice is Manual, so a new session would not list it;
 * `locked`: synced core `Allow Full access` master unlock is off. */
export type SkipPermissions = 'unavailable' | 'available' | 'disabled' | 'needs_setting' | 'locked';
export interface AcpModeOption {
  canonical: CanonicalMode;
  native?: string;
  live: boolean;
  applies_after_restart?: boolean;
}
export interface ModeState {
  skip: SkipPermissions;
  /** A walk to a picked mode: `error` is absent while it runs and the reason once it stopped short. */
  walk?: { target: string; error?: string };
  /** ACP canonical modes advertised by the session (live-switchable vs launch-only). Absent for Claude/Codex/Shell. */
  available?: AcpModeOption[];
  /** Stored startup mode updated mid-session for a launch-only ACP choice (`Applies after restart`). */
  pending_restart_mode?: CanonicalMode;
}

/** V2-CF4: crates/nunchiro-core/src/chat/kids.rs. A child whose launch was seen but whose end was not is `unknown`;
 * `started_at` (epoch seconds, the launch record's own timestamp) is the only time a transcript states. */
export type KidState = 'working' | 'done' | 'failed' | 'unknown';
export interface Kid {
  id: string;
  label: string;
  state: KidState;
  started_at?: number;
}

/** V2-5b: crates/nunchiro-core/src/problems.rs `Case`; `core_unreachable` is the window's own. */
export type ProblemCase = 'not_installed' | 'logged_out' | 'usage_limit' | 'hook_trust' | 'machine_unreachable' | 'version_mismatch' | 'folder_permission' | 'holder_restart' | 'set_aside' | 'unexpected' | 'acp_no_answer' | 'acp_refused' | 'core_unreachable' | 'agent_changed';
export interface Problem {
  case: ProblemCase;
  cause: string;
  /** The usage limit's reset time as the agent printed it. */
  reset?: string;
  details?: string;
}

/** V2-1b: an item restored after a core restart, not yet proved again by fresh evidence ("checking"). It still
 * counts as waiting everywhere; it is never answerable from the window. */
export const checking = (d: Decision) => !d.actionable && d.reconciled === true && !['stale', 'background', 'board', 'owner'].includes(d.kind);
/** V2-1b: how long a restored item waits for fresh evidence before the window offers its terminal. */
export const CHECK_MS = 10_000;

/** One word per state, so state never reads from colour alone. */
export type Status = 'waiting' | 'limited' | 'stale' | 'working' | 'idle' | 'done' | 'failed';

/** Ticket 286 item 1 r5 (card C-20261106-06): the session's state as its agent stands: an agent that quit reads
 * `exited` though the shell it left still runs. Every "done / ended" reading follows this; only the terminal and what
 * stops or quits the shell follow `state`. */
export const agentState = (s: Session): SessionState => (s.agent_ended && s.state === 'running' ? 'exited' : s.state);

/** Look 1117 v5 (C S3-6): the word for a session's state. A resumable one reads "Resumable" everywhere (tree, header, tab,
 *  status bar), not "done". */
export const statusKey = (s: Session): Key => (stuckAgent(s) ? 'mw.status.stuck' : blockedInput(s) ? 'mw.status.inputBlocked' : s.state === 'resumable' && status(s) === 'done' ? 'mw.status.resumable' : (`mw.status.${shownStatus(s)}` as Key));

/** Look 1117 v12 B N11-S2-3: the state as the tab, the tree and the status bar show it: a turn blocked in `agent ask --wait`
 *  reads "waiting for an answer", and a session at rest with active descendants reads "ready to chat". Only shown: what acts
 *  on a running turn (the composer, Stop, alerts) keeps `status`. */
export type Shown = Status | 'asked' | 'ready';
export const shownStatus = (s: Session): Shown =>
  s.attention.asking && status(s) === 'working'
    ? 'asked'
    : s.attention.waiting_for_children && status(s) === 'idle'
      ? 'ready'
      : status(s);

/** Look 1117 v10 N10-S2-3: `byId` plus each resumed run under the ids of the runs it continues. A resume gives the seat a
 *  new id and drops the old rows, while the room's lines, a worker's parent and a lead's merge card (v13 B N13-S3-3) still
 *  name the old id. Every lookup of a session by an id something else kept goes through this. */
export function withResumed(byId: Map<string, Session>, sessions: Session[]) {
  const all = new Map(byId);
  for (const s of sessions) for (const old of s.resumed_from ?? []) if (!all.has(old)) all.set(old, s);
  return all;
}

/** v19-Q9-cx: a live session whose terminal refused the last write reads as broken, "not reading input", not idle. */
export const blockedInput = (s: Session) => !!s.attention.input_blocked && agentState(s) === 'running';
/** Ticket 1191: a live session whose agent process makes no progress reads as broken, "stuck", not idle. */
export const stuckAgent = (s: Session) => !!s.attention.stuck && agentState(s) === 'running';

/** Items that wait for the user: a stale flag reads as stale, a background note (N12-S2-4) as working. */
export const asks = <D extends Decision>(items: D[]) => items.filter((d) => d.kind !== 'stale' && d.kind !== 'background');

export function status(s: Session): Status {
  // Look v33 S3-3: orange is "your turn" only; an ended or failed agent waits for nothing (the core sends no items for it).
  if (asks(s.pending).length > 0 || (s.attention.waiting && agentState(s) === 'running')) return 'waiting';
  // A failed handoff check waits for the user's pick (lead/Turnover.tsx): the row reads "needs you".
  if (s.turnover?.state === 'failed' && agentState(s) === 'running') return 'waiting';
  if (s.limit) return 'limited'; // ticket 372: the core sends it for a live session while its screen shows the limit
  if (s.state === 'failed' || s.attention.failed || s.problem || blockedInput(s) || stuckAgent(s)) return 'failed'; // V2-5b: a card is a failure
  if (agentState(s) !== 'running') return 'done';
  if (s.attention.stale) return 'stale';
  if (s.attention.working) return 'working';
  return 'idle';
}

/** Ticket 740: the catalogue key of each kind's word (accessible names, notifications), never an English literal. */
export const kindKey: Record<DecisionKind, Key> = {
  permission: 'decisions.kindPermission',
  question: 'decisions.kindQuestion',
  dialog: 'decisions.kindDialog',
  background: 'walk8.kind.background',
  stale: 'walk8.kind.stale',
  board: 'walk8.kind.board', // v1b-18
  owner: 'walk8.kind.owner', // v1a-23
};

/** Forward-compatible label key lookup for `Decision.kind` (never returns undefined or prototype properties). */
export const safeKindKey = (kind: string): Key => (Object.hasOwn(kindKey, kind) ? kindKey[kind as DecisionKind] : 'walk8.kind.owner');

/** V2-9a: tree.toml as the core serves it (groups in creation order, pinned project paths, fold keys). */
export interface TreeState {
  groups: { name: string; projects: string[] }[];
  pins: string[];
  folded: string[];
  /** F15: projects added by picking their folder, shown with no session (absent when none). */
  added?: string[];
  /** 370: the names the owner chose, by project path (absent when none); a project not listed reads as its folder name. */
  names?: Record<string, string>;
}

/** One edit the core accepts; the reply is the whole tree after it. */
export type TreeEdit =
  | { op: 'group_create'; name: string; project: string }
  | { op: 'group_rename'; from: string; to: string }
  | { op: 'group_dissolve'; name: string }
  | { op: 'project_move'; project: string; group: string | null; index?: number }
  | { op: 'pin'; project: string; pinned: boolean }
  | { op: 'add'; project: string; added: boolean }
  | { op: 'project_name'; project: string; name: string }
  | { op: 'fold'; key: string; folded: boolean }
  | { op: 'fold_set'; folded: string[] };

/** One waiting ask as the core projects it for this device (crates/nunchiro-core/src/queue/view.rs `AskView`). A surface
 *  renders these and never switches on `kind` (metrics only). Unknown shapes read as cancel only, unknown actions as
 *  nothing. */
export type AskShape = 'reply' | 'confirm' | 'handoff' | 'receipt' | 'unknown';
export type AskAction =
  | { type: 'yes' | 'no' | 'undo' | 'done' | 'take_control' | 'handle_on_mac' | 'open_link' | 'unknown' }
  | { type: 'words'; index?: number }
  | { type: 'choose'; index: number; label: string };
export interface AskView {
  v: number;
  id: string;
  shape: AskShape;
  tier: 'tap' | 'hold' | 'step_up' | 'mac_only';
  title: string;
  body?: unknown[];
  says?: string;
  /** What the asking session read from outside first: calm metadata, never a warning. */
  taint?: 'tool' | 'web' | 'mail';
  foreign?: boolean;
  bound: string;
  evidence?: string;
  expires_ms?: number;
  undo_ms?: number;
  actions: AskAction[];
  blocks?: string;
  who: { session: string; place?: string };
  kind: string;
  /** Set on another device: the Mac whose window alone can allow this Mac app request. */
  mac?: string;
}
