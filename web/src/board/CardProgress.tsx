// What an open task says about its work on its card in the watch view (WatchGrid.tsx): its pull request as the core's last
// look saw it, and the five steps as bars. Both come from what the window already reads: a request for each card would grow with the Board.
import { useMemo } from 'react';
import type { CoreClient } from '../api';
import { STAGES } from '../lead/TaskBoard';
import { useTasks } from '../lead/tasks';
import type { Session } from '../types';
import type { T } from './Board';
import type { Card, PullNow } from './model';
import { STATE_PRESENTATION } from './prFacts';
import { stepsOf } from './steps';
import { finished } from './tasks';

const pulls = (card: Card) => (card.links ?? []).filter((l) => l.kind === 'pr');

/** Its checks say more than "Open"; a draft stays a draft, whatever its checks say. */
const CHECKS = {
  pass: { label: 'pr.checks.pass', tone: 'var(--ok)' },
  fail: { label: 'pr.checks.fail', tone: 'var(--bad)' },
  pending: { label: 'pr.checks.pending', tone: 'var(--run)' },
} as const;
const lookOf = (now: PullNow) => (now.state === 'open' && now.checks !== 'none' ? CHECKS[now.checks] : STATE_PRESENTATION[now.state]);

/** The pull request that is still open, else the last one; only its number when nobody looked. */
function PullLine({ t, card }: { t: T; card: Card }) {
  const prs = pulls(card);
  const pr = prs.find((l) => l.now?.state === 'open' || l.now?.state === 'draft') ?? prs.at(-1);
  if (!pr) return null;
  const look = pr.now && lookOf(pr.now);
  return (
    <span className="wpr">
      {look && <i style={{ background: look.tone }} aria-hidden />}#{pr.number} {look && t(look.label)}
    </span>
  );
}

/** The bars of the detail's steps (steps.ts). */
function StepBars({ t, core, card, sessions }: { t: T; core: CoreClient; card: Card; sessions: ReadonlyMap<string, Session> }) {
  const all = useMemo(() => [...sessions.values()], [sessions]);
  const task = useTasks(core, card.project, true, all).tasks.find((x) => x.id === card.id);
  // The list is read less often than the board: its close is an earlier one when the card is not finished.
  const at = task ? stepsOf(card, { ...task, closed: undefined }, pulls(card)[0]?.now ?? null) : [];
  const now = at.findIndex((x) => x === 'now' || x === 'you');
  if (now < 0) return null;
  return (
    <span className="wsteps" title={`${t(`tboard.stage.${STAGES[now]!}`)} · ${t('board.story.step.now')}`}>
      {at.map((x, i) => (
        <i key={STAGES[i]} data-at={x || undefined} />
      ))}
    </span>
  );
}

/** A task that waits or has not started has no bars: nobody works on it. */
const AT_WORK = ['working', 'review', 'needs_you'];

export function CardProgress({ t, core, card, sessions }: { t: T; core: CoreClient; card: Card; sessions: ReadonlyMap<string, Session> }) {
  if (card.source !== 'item' || finished(card)) return null;
  return (
    <>
      <PullLine t={t} card={card} />
      {AT_WORK.includes(card.item_status ?? '') && <StepBars t={t} core={core} card={card} sessions={sessions} />}
    </>
  );
}
