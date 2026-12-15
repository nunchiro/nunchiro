// The PR & Merge Queue: how to open it, and how its rows are made from what the window can read. Pure, so a test needs no
// window (pr/PrQueueView.tsx draws it).
import type { PrItem } from '../api';
import { tier, type Tier } from './readiness';

export const PR_QUEUE_EVENT = 'nunchiro:pr.queue';
export const openPrQueue = (): void => void window.dispatchEvent(new CustomEvent(PR_QUEUE_EVENT));

export const QUEUE_STATES = ['draft', 'open', 'checks_pass', 'checks_fail', 'approved', 'merged'] as const;
export type QueueState = (typeof QUEUE_STATES)[number];

/** A session that shows a PR: the one its chat linked, or the one of the branch in its folder. */
export interface Owner {
  id: string;
  name: string;
  project: string;
  running: boolean;
}
export interface Seen {
  url: string;
  state: string;
  owner: Owner;
  failed?: string[];
}
export interface QueueRow {
  url: string;
  repo: string;
  number: number;
  /** Only a PR the core listed has one. */
  title?: string;
  state: QueueState;
  /** Merge readiness, for a listed PR (pr/readiness.ts). */
  tier?: Tier;
  failed: string[];
  owners: Owner[];
}

/** The transcript is outside text: only a plain https GitHub pull link becomes a row. */
const PULL = /^https:\/\/github\.com\/((?!\.{1,2}\/)[\w.-]+\/(?!\.{1,2}\/)[\w.-]+)\/pull\/(\d+)$/;

/** A failing check is said before an approval: the row must not read as ready while it is not. */
const listedState = (p: PrItem): QueueState => (p.draft ? 'draft' : p.checks === 'fail' ? 'checks_fail' : p.review === 'APPROVED' ? 'approved' : p.checks === 'pass' ? 'checks_pass' : 'open');

const RANK: Record<QueueState, number> = { approved: 0, checks_pass: 1, open: 2, checks_fail: 3, draft: 4, merged: 5 };
const rank = (r: QueueRow) => r.tier ?? RANK[r.state];

/** One row per PR, best to merge first, merged last. `listed` (the core's open PRs) wins over `live` (the core's last
 *  polled state), which wins over what a session saw. A closed PR is in no queue. */
export function queueRows(listed: PrItem[], seen: Seen[], live: ReadonlyMap<string, string>): QueueRow[] {
  const rows = new Map<string, QueueRow>();
  for (const p of listed) {
    if (!PULL.test(p.url)) continue;
    rows.set(p.url, { url: p.url, repo: p.repo, number: p.number, title: p.title, state: listedState(p), tier: tier(p), failed: [], owners: [] });
  }
  for (const s of seen) {
    const m = PULL.exec(s.url);
    if (!m) continue;
    let row = rows.get(s.url);
    if (!row) {
      const state = QUEUE_STATES.find((q) => q === (live.get(s.url) ?? s.state));
      if (!state) continue;
      row = { url: s.url, repo: m[1], number: Number(m[2]), state, failed: [], owners: [] };
      rows.set(s.url, row);
    }
    if (s.failed?.length) row.failed = s.failed;
    if (!row.owners.some((o) => o.id === s.owner.id)) row.owners.push(s.owner);
  }
  for (const r of rows.values()) r.owners.sort((a, b) => Number(b.running) - Number(a.running));
  return [...rows.values()].sort((a, b) => rank(a) - rank(b) || b.number - a.number);
}

/** Every word of `query` is in the title, the repository, `#n`, or an owning session's name or project. */
export function matches(row: QueueRow, query: string): boolean {
  const text = [row.title, row.repo, `#${row.number}`, ...row.owners.flatMap((o) => [o.name, o.project])].join(' ').toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((w) => text.includes(w));
}
