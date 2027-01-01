// What an open task says about its work on its card in the watch view (WatchGrid.tsx): its pull request as the core's last
// look saw it, and the five steps as bars. Both come from what the window already reads: a request for each card would grow with the Board.
import { useMemo } from 'react';
import type { CoreClient } from '../api';
import type { Key } from '../i18n';
import { STAGES } from './taskHelpers';
import { useTasks } from '../lead/tasks';
import type { Session } from '../types';
import type { T } from './Board';
import { prLinkUrl } from './CardParts';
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

export type CardPrLook = { number: string; url: string | null; look: { label: Key; tone: string } | null; bad?: boolean };

/** The pull request that is still open, else the last one; only its number when nobody looked. */
export function itemPull(card: Card): CardPrLook | null {
  if (card.source !== 'item' || finished(card)) return null;
  const prs = pulls(card);
  const pr = prs.find((l) => l.now?.state === 'open' || l.now?.state === 'draft') ?? prs.at(-1);
  if (!pr) return null;
  const look = pr.now ? lookOf(pr.now) : null;
  const bad = pr.now ? (pr.now.state === 'open' && pr.now.checks === 'fail') || pr.now.state === 'closed' : false;
  return { number: String(pr.number), url: prLinkUrl(pr.repo, pr.number), look, bad };
}

function PullLine({ t, card }: { t: T; card: Card }) {
  const pr = itemPull(card);
  if (!pr) return null;
  return (
    <span className="wpr" data-bad={pr.bad || undefined}>
      {pr.look && <i style={{ background: pr.look.tone }} aria-hidden />}#{pr.number}
      {pr.look ? ` ${t(pr.look.label)}` : ''}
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

/** A task at work (or waiting after work began) shows its step bars; an unstarted task has none. */
const AT_WORK = ['working', 'review', 'needs_you'];

export function CardProgress({ t, core, card, sessions, hidePr = false }: { t: T; core: CoreClient; card: Card; sessions: ReadonlyMap<string, Session>; hidePr?: boolean }) {
  if (card.source !== 'item' || finished(card)) return null;
  const showSteps = AT_WORK.includes(card.item_status ?? '') || !!card.workers?.length || !!card.result || !!card.receipt;
  return (
    <>
      {!hidePr && <PullLine t={t} card={card} />}
      {showSteps && <StepBars t={t} core={core} card={card} sessions={sessions} />}
    </>
  );
}
