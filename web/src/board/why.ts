// The core's own words for a task's state (item_ops.rs `derive_item_status`, board/items.rs `derive_code`) in plain words of
// the window's language. tests/board-why.spec.ts reads the reasons from the core's source, so a new one without a line fails.
import type { T } from './Board';

export const ACTOR_KEY = {
  owner: 'board.item.actor.owner',
  external: 'board.item.actor.external',
  writer: 'board.item.actor.writer',
  coordinator: 'board.item.actor.coordinator',
  none: 'board.item.actor.none',
  // The core's own word (`waits_for`), which also tells a reviewer, another task and an outside event apart.
  lead: 'board.item.actor.coordinator',
  reviewer: 'board.story.reviewer',
  task: 'board.story.task',
  event: 'board.story.event',
} as const;

/** `{x}` stands for a part that the core fills in. */
const WHY = {
  'open owner ask': 'board.why.ask',
  'start breaker open': 'board.why.breaker',
  'merge approval pending': 'board.why.merge',
  'blocker {id} is missing': 'board.why.missing',
  'blocker {id} was dropped': 'board.why.gone',
  'seat needs decision': 'board.why.decision',
  'waiting: {note}': 'board.why.waiting',
  'blocked by {ids}': 'board.why.blocked',
  'PR #{n} checks pending': 'board.why.pr',
  'waits for its Lead': 'board.why.lead',
  'owner custody': 'board.why.held',
  'writer working': 'board.why.working',
  'writer resting, unsettled': 'board.why.resting',
  'resting, no result yet': 'board.why.resting',
  'reviewer working, no verdict yet': 'board.why.reviewing',
  'reviewer resting, no verdict yet': 'board.why.reviewRests',
  'reviewer stopped with no verdict': 'board.why.reviewStopped',
  'review out of date': 'board.why.stale',
  'merge approved': 'board.why.mergeYes',
  'approved, awaiting merge': 'board.why.reviewed',
  'approved': 'board.why.approved',
  'changes requested': 'board.why.changes',
  'settled as done': 'board.why.done',
  'settled as failed': 'board.why.failed',
  'settled as blocked': 'board.why.stuck',
  'ready for review': 'board.why.ready',
  'no seat worked yet': 'board.why.unstarted',
  'stopped with no result': 'board.why.stopped',
  'closed (merged)': 'board.story.closed.merged',
  'closed (done)': 'board.story.closed.done',
  'closed (removed)': 'board.story.closed.removed',
  'closed (dropped)': 'board.why.dropped',
} as const;
const LINES = Object.entries(WHY).map(([line, key]) => [new RegExp(`^${line.replace(/[()]/g, '\\$&').replace(/\{(\w+)\}/g, '(?<$1>.+)')}$`, 's'), key] as const);

/** The reason in plain words; one that this window does not know stays as the core says it. */
export function whyWords(t: T, why: string): string {
  for (const [line, key] of LINES) {
    const m = line.exec(why);
    if (m) return t(key, m.groups);
  }
  return why;
}
