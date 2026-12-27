// The five steps of a task's card, each only from its own stored fact. Plan has none: nothing in the ledger says that a
// plan is finished, so it stays empty, also on a closed task.
import type { PrView } from '../api';
import type { TaskView } from '../lead/tasks';
import type { Card } from './model';
import { broken } from './tasks';

/** `now` or `you`: the newest step with a fact, while the task is open (`you`: the task waits for the person). */
export type StepAt = '' | 'done' | 'now' | 'you';

/** In the order of TaskBoard.tsx `STAGES`. `view`: the task's one pull request as it is now, when it could be read. */
export function stepsOf(card: Card, task: TaskView, view: PrView | null): StepAt[] {
  const { closed, review } = task;
  const prs = (card.links ?? []).filter((l) => l.kind === 'pr');
  // A receipt has no time: on an open task it counts only when it names the commit that the pull request has now.
  const sha = card.receipt_by === 'core' && card.receipt && !broken(card) ? card.receipt.sha : '';
  const facts = [
    false,
    !!task.seats?.some((s) => s.writes),
    !!review?.pass && !task.stale && !card.review_stale,
    (sha.length >= 7 && (!!closed || !!view?.head.startsWith(sha))) || (prs.length === 1 && view?.checks === 'pass'),
    closed ? closed.how === 'merged' || (closed.how === 'done' && !closed.open_work) : prs.length > 0 && prs.every((l) => l.seen === 'merged'),
  ];
  const newest = closed ? -1 : facts.lastIndexOf(true);
  return facts.map((on, i) => (!on ? '' : i !== newest ? 'done' : card.item_status === 'needs_you' ? 'you' : 'now'));
}
