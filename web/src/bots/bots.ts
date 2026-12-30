// Ticket 1168 (mockup docs/design/bots-1166.html): a bot as the core keeps it (crates/nunchiro-core/src/team/bots.rs). It is
// the teammate with the same id, plus a face, a seat and a model rule; `team_list` answers both lists in the same order.
import { useSyncExternalStore } from 'react';
import type { CoreClient } from '../api';
import { sitsHere } from '../lead/lead';
import { shownStatus, type Session } from '../types';

export type Seat = { kind: 'none' } | { kind: 'chief' } | { kind: 'lead'; project: string };
export type BotFace = { shape: string; tile: string };
export type FaceAccent = 'lilac' | 'sky' | 'mint' | 'peach' | 'teal' | 'slate' | 'gold' | 'coral';
export type FaceExtra = 'none' | 'glasses' | 'hat' | 'badge' | 'headphones' | 'visor' | 'spark';
export type FaceSidecar =
  | { kind: 'image'; v: number; sha256: string; source: 'upload' | 'generated'; at: number }
  | { kind: 'drawn'; v: number; accent: string; extra: string };

export const FACE_ACCENTS: readonly FaceAccent[] = ['lilac', 'sky', 'mint', 'peach', 'teal', 'slate', 'gold', 'coral'];

export type Bot = {
  id: string;
  name: string;
  job: string;
  face: BotFace;
  seat: Seat;
  agent: string;
  model: { rule: 'follow' } | { rule: 'pinned'; model: string; effort?: string | null };
  v1?: { project?: string; effort?: string; level?: string; level_max?: string; next_level?: string };
};

/** A bot's track record (team/track.rs): counted by the core per model family x task kind; no request writes it. A row
 *  under five tasks is a small sample, shown so and never used to pick. */
export type TrackRow = { kind: string; family: string; done: number; passed: number; dropped: number; small: boolean };
export type TrackRecord = { since?: number | null; tasks: number; places: number; passed: number; reviews: number; found: number; families: Record<string, number>; rows: TrackRow[] };

/** What a face's eyes say: closed (resting), down and reading (working), on you (needs you). */
export type Eyes = 'rest' | 'work' | 'look';
/** A seat or a row with no bot record wears the default face. */
export const LEAD_FACE: BotFace = { shape: 'bot', tile: 'slate' };
/** The bot's state is its seat's: the session it sits in waits for the person, works, or neither (no seat runs: resting). */
export const eyesOf = (sessions: Session[], id: string) => eyesIn(sessions.find((s) => sitsHere(s, id) && s.state === 'running'));
/** The same of one session, on whichever Mac it runs. */
export function eyesIn(seat: Session | undefined): Eyes {
  const st = seat?.state === 'running' ? shownStatus(seat) : null;
  return st === 'waiting' ? 'look' : st === 'working' ? 'work' : 'rest';
}

// The Bots view is the window's (App.tsx owns the modal); a Settings page or a command asks for it from anywhere.
const asks = new Set<(id?: string, error?: unknown) => void>();
export const openBots = (id?: string, error?: unknown) => asks.forEach((f) => f(id, error));
/** `openBots(LEVELS_FOLD)`: the roster with Models and limits (the level table) open. */
export const LEVELS_FOLD = '#levels';
/** `openBots(id + MEMORY_TAB)`: that bot's page on its Memory tab. */
export const MEMORY_TAB = '#memory';
export const onOpenBots = (f: (id?: string, error?: unknown) => void) => (asks.add(f), () => void asks.delete(f));

/** The 36 faces a bot can have (the core's `SHAPES` and `TILES`, team/bots.rs): six heads on six tiles. */
const SHAPES = ['bun', 'bear', 'round', 'drop', 'cat', 'bot'];
const TILES = ['lilac', 'sky', 'mint', 'peach', 'teal', 'slate'];
const faceAt = (k: number): BotFace => ({ shape: SHAPES[k % 6], tile: TILES[Math.floor(k / 6) % 6] });
const indexOf = (f: BotFace) => TILES.indexOf(f.tile) * 6 + SHAPES.indexOf(f.shape);
/** A face no bot has, for a bot not made yet: the next one after `from`, seven places on each time (as the core steps,
 *  so the head and the tile both change), or a first one picked by `start`. With all 36 in use, the next one anyway. */
export function freeFace(taken: BotFace[], from: BotFace | number): BotFace {
  const at = typeof from === 'number' ? from - 7 : indexOf(from);
  const used = new Set(taken.map(indexOf));
  for (let n = 1; n <= 36; n++) if (!used.has((at + 7 * n + 36) % 36)) return faceAt((at + 7 * n + 36) % 36);
  return faceAt((at + 7 + 36) % 36);
}

/** A bot's first chat while it lasts (the core's `First`, team/bots/first.rs): it wrote its SOUL file, and the seat its
 *  template asks for. */
export type First = { wrote: boolean; seat?: 'lead' | 'chief' | null };
export type SoulReply = { id: string; text: string; first?: First | null };

// Which bots are in their first chat, as the chat's cards last read it (FirstChat.tsx): the chat's header says so.
const firstChats = new Set<string>();
const firstSubs = new Set<() => void>();
export function markFirstChat(id: string, on: boolean) {
  if (firstChats.has(id) === on) return;
  if (on) firstChats.add(id);
  else firstChats.delete(id);
  firstSubs.forEach((f) => f());
}
export const useFirstChat = (id: string | null | undefined) =>
  useSyncExternalStore(
    (f) => (firstSubs.add(f), () => void firstSubs.delete(f)),
    () => !!id && firstChats.has(id),
  );

// The one-step dialog is the window's (App.tsx mounts it once): the Bots view and the palette ask for it.
// `askNewBot('chief')` opens it with the office notes chosen. Anything else a press hands in is ignored.
const news = new Set<(template?: 'chief') => void>();
export const askNewBot = (template?: unknown) => news.forEach((f) => f(template === 'chief' ? 'chief' : undefined));
export const onNewBot = (f: (template?: 'chief') => void) => (news.add(f), () => void news.delete(f));
// Starter templates gallery modal: opened from Bots view or New bot dialog.
const galleryAsks = new Set<() => void>();
export const askTemplates = () => galleryAsks.forEach((f) => f());
export const onTemplates = (f: () => void) => (galleryAsks.add(f), () => void galleryAsks.delete(f));
// The same for "Hand to a bot": the worktree whose row asked.
const hands = new Set<(path: string) => void>();
export const askHand = (path: string) => hands.forEach((f) => f(path));
export const onHand = (f: (path: string) => void) => (hands.add(f), () => void hands.delete(f));

export type LocalSkillSource = 'agents' | 'claude' | 'codex' | 'nunchiro';
export type SkillAttachMode = 'copy' | 'move_global';

export type AttachedBotSkill = {
  name: string;
  bytes: number;
  description: string;
  moved_from?: LocalSkillSource;
  moved_from_path?: string;
  can_restore_global: boolean;
};

export type DisabledGlobalSkill = {
  source_kind: LocalSkillSource;
  name: string;
  display_path: string;
  attached_bots: string[];
  moved_at_ms: number;
};

export type LocalSkillCandidate = {
  name: string;
  source_kind: LocalSkillSource;
  display_path: string;
  bytes: number;
  description: string;
  is_symlink: boolean;
  already_attached: boolean;
  extra_files_count: number;
  ineligible_reason?: string;
};

export type BotSkillsListReply = {
  bot_id: string;
  skills: AttachedBotSkill[];
  max_skills: number;
  disabled_globals?: DisabledGlobalSkill[];
};

export type BotLocalSkillsScanReply = {
  skills: LocalSkillCandidate[];
  disabled_globals?: DisabledGlobalSkill[];
};

export type BotSkillRestoredReply = {
  source_kind: LocalSkillSource;
  name: string;
  restored_path: string;
  skills?: AttachedBotSkill[];
  disabled_globals?: DisabledGlobalSkill[];
};

const BOT_SKILL_OP = {
  list: 'bot_skills_list',
  scan: 'bot_local_skills_scan',
  attach: 'bot_skill_attach',
  remove: 'bot_skill_remove',
  restoreGlobal: 'bot_skill_restore_global',
} as const;

type BotSkillOp = (typeof BOT_SKILL_OP)[keyof typeof BOT_SKILL_OP];

function callBotSkill<T>(core: CoreClient, op: BotSkillOp, body: Record<string, unknown>): Promise<T> {
  return core.request({ op, ...body }) as Promise<T>;
}

export const listBotSkills = (core: CoreClient, botId: string) =>
  callBotSkill<BotSkillsListReply>(core, BOT_SKILL_OP.list, { bot_id: botId });

export const scanLocalSkills = (core: CoreClient, botId: string) =>
  callBotSkill<BotLocalSkillsScanReply>(core, BOT_SKILL_OP.scan, { bot_id: botId });

export const attachLocalSkill = (
  core: CoreClient,
  botId: string,
  sourceKind: LocalSkillSource,
  name: string,
  mode: SkillAttachMode,
) =>
  callBotSkill<BotSkillsListReply>(core, BOT_SKILL_OP.attach, {
    bot_id: botId,
    source_kind: sourceKind,
    name,
    mode,
  });

export const removeBotSkill = (core: CoreClient, botId: string, name: string, restoreGlobal = false) =>
  callBotSkill<BotSkillsListReply>(core, BOT_SKILL_OP.remove, {
    bot_id: botId,
    name,
    ...(restoreGlobal ? { restore_global: true } : {}),
  });

export const restoreGlobalSkill = (core: CoreClient, sourceKind: LocalSkillSource, name: string, botId: string) =>
  callBotSkill<BotSkillRestoredReply>(core, BOT_SKILL_OP.restoreGlobal, {
    source_kind: sourceKind,
    name,
    bot_id: botId,
  });
