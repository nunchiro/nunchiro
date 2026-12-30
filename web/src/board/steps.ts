// The five steps of a task's card, each only from a stored fact about this work. Plan has none: nothing in the ledger says
// that a plan is finished, so it stays empty. That a task was closed says nothing about its build or its checks.
import type { PrView } from '../api';
import type { TaskView } from '../lead/tasks';
import type { Card } from './model';
import { broken } from './tasks';

/** `now` or `you`: the newest step with a fact, while the task is open (`you`: the task waits for the person). */
export type StepAt = '' | 'done' | 'now' | 'you';

/** In the order of TaskBoard.tsx `STAGES`. `view`: the task's one pull request as it is now, when it could be read. */
export function stepsOf(card: Card, task: TaskView, view: Pick<PrView, 'head'> | null): StepAt[] {
  const { closed, review } = task;
  const prs = (card.links ?? []).filter((l) => l.kind === 'pr');
  // A receipt has no time, so it counts only when it names the commit that the one pull request has now.
  const sha = card.receipt_by === 'core' && card.receipt && !broken(card) ? card.receipt.sha : '';
  const gate = sha.length >= 7 && prs.length === 1 && !!view?.head.startsWith(sha);
  const passed = !!review?.pass && !task.stale && !card.review_stale;
  const merged = closed?.how === 'merged' || (prs.length > 0 && prs.every((l) => (l.now?.state ?? l.seen) === 'merged'));
  // The worker's report counts until a later review asks for changes.
  const built = (card.result?.outcome === 'done' && !(review && !review.pass && review.at > card.result.at)) || passed || gate || merged;
  const landed = closed ? closed.how === 'merged' || (closed.how === 'done' && !closed.open_work) : merged;
  const facts = [false, built || (!closed && !!task.seats?.some((s) => s.writes)), passed, gate, landed];
  const newest = closed ? -1 : facts.lastIndexOf(true);
  return facts.map((on, i) => (!on ? '' : i !== newest ? 'done' : card.item_status === 'needs_you' ? 'you' : 'now'));
}
