// Stands in for the core's answers about usage, so that a test chooses the days, the prices and the Macs.
import type { Page } from '@playwright/test';
import type { AgyLimits } from '../src/api';
import type { AccountUsage, Bucket, Detail, Group, ProviderId, Sum } from '../src/usage/UsageDetail';
import { expect, openWindow } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const PROVIDERS: ProviderId[] = ['claude', 'codex', 'antigravity'];
export type Split = { tokens: number; cost_micro: number; unpriced?: number };
export type Machine = { machine: string; detail: (days: number) => Detail };

// The day of this Mac, as the core counts it: days since 1970-01-01 in local time.
export const today = () => Math.floor((Date.now() - new Date().getTimezoneOffset() * 60_000) / 86_400_000);
export const short = (day: number) => new Date(day * 86_400_000).toLocaleDateString('en', { month: 'short', day: 'numeric', timeZone: 'UTC' });

/** An answer whose range ends `ago` days before today; `used` gives what a provider used on the day `back` days before that end. */
export function answer(days: number, used: (p: ProviderId, back: number) => Split | undefined, more: Partial<Detail> = {}, ago = 0): Detail {
  const end = today() - ago;
  const none = { tokens: 0, cost_micro: 0 };
  const series: Bucket[] = Array.from({ length: days }, (_, i) => {
    const day = end - (days - 1) + i;
    const at = (p: ProviderId) => used(p, end - day) ?? none;
    return { start: day * 86_400, span_secs: 86_400, day, span_days: 1, claude: at('claude'), codex: at('codex'), antigravity: at('antigravity') };
  });
  const sum = (list: Split[]): Sum => ({
    tokens: list.reduce((n, s) => n + s.tokens, 0),
    parts: [list.reduce((n, s) => n + s.tokens, 0), 0, 0, 0],
    cost_micro: list.reduce((n, s) => n + s.cost_micro, 0),
    unpriced: list.reduce((n, s) => n + (s.unpriced ?? 0), 0),
    turns: 1,
  });
  const agents = PROVIDERS.map((p): Group => ({ key: p, sessions: 1, ...sum(series.map((b) => b[p])) })).filter((g) => g.tokens > 0);
  return {
    days,
    total: sum(series.flatMap((b) => PROVIDERS.map((p) => b[p]))),
    active_days: series.filter((b) => PROVIDERS.some((p) => b[p].tokens > 0)).length,
    first_day: end - 41,
    daily: Array(42).fill(0),
    hours: [],
    series,
    agents,
    models: [],
    folders: [],
    sessions: [],
    partial: false,
    ...more,
  };
}

export async function openUsage(app: Page, local: Machine['detail'], peers: Machine[] = [], agy?: AgyLimits) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: { op: string; machine?: string; days?: number; request?: { op: string; days?: number } } };
      const reply = (ok: unknown) => ws.send(JSON.stringify({ id: msg.id, response: { Ok: ok } }));
      const r = msg.request;
      if (r?.op === 'machine_status') {
        const channel = { state: 'up', since_ms: 0, local_protocol: 2 };
        return reply({ type: 'machines', machines: peers.map((p) => ({ machine: p.machine, status: 'ready', channel, access: 'auto', projects: {} })) });
      }
      if (r?.op === 'account_usage' && agy) return reply({ type: 'account_usage', rows: [], agy_limits: agy });
      if (r?.op === 'usage_detail') return reply({ type: 'usage_detail', detail: local(r.days ?? 30) });
      const peer = r?.op === 'remote' ? peers.find((p) => p.machine === r.machine) : undefined;
      if (peer && r?.request?.op === 'usage_detail') return reply({ type: 'usage_detail', detail: peer.detail(r.request.days ?? 30) });
      if (peer && r?.request?.op === 'account_usage') return reply({ type: 'account_usage', rows: [] });
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'usage');
  const root = app.locator('#s-usage');
  await expect(root).toBeVisible();
  await root.locator('[data-mode="cost"]').click(); // the page opens on Limits
  return root;
}

const seconds = () => Math.floor(Date.now() / 1000);
const noUse = { tokens: 0, cost_micro: 0, unpriced: 0 };
/** An account whose weekly limit resets in `days` days; another reset time is another account. */
export const accountRow = (agent: 'claude' | 'codex', left_pct: number, days: number): AccountUsage => ({ agent, id: 'own', today: 0, week: 0, partial: false, last_24h: noUse, last_7d: noUse, weekly: { left_pct, resets_at: seconds() + days * 86_400 }, limits_at: seconds() });

/** `detail` may answer later, or fail with an Error. */
export type Mac = { rows: AccountUsage[]; detail: () => Detail | Error | Promise<Detail>; agy?: AgyLimits; offline?: boolean };
/** Answers for this Mac and for the linked ones. `asked`: each question for Cost and Tokens, as "Mac account". */
export async function macs(app: Page, here: Mac, linked: Record<string, Mac>) {
  const asked: string[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((raw) => ws.send(raw));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const ok = (value: unknown) => ws.send(JSON.stringify({ id: msg.id, response: { Ok: value } }));
      const r = msg.request;
      if (r?.op === 'machine_status') return ok({ type: 'machines', machines: Object.keys(linked).map((machine) => ({ machine, status: 'ready', channel: { state: linked[machine]!.offline ? 'down' : 'up', since_ms: 0, local_protocol: 2 }, access: 'auto', projects: {} })) });
      const mac = r?.op === 'remote' ? linked[r.machine] : here;
      const q = r?.op === 'remote' ? r.request : r;
      if (mac && q?.op === 'account_usage') return ok({ type: 'account_usage', rows: mac.rows, ...(mac.agy ? { agy_limits: mac.agy } : {}) });
      if (mac && q?.op === 'usage_detail') {
        asked.push(`${r.op === 'remote' ? r.machine : 'here'} ${q.account ?? 'all'}`);
        const send = (detail: Detail | Error) => (detail instanceof Error ? ws.send(JSON.stringify({ id: msg.id, response: { Err: detail.message } })) : ok({ type: 'usage_detail', detail }));
        const detail = mac.detail();
        return void (detail instanceof Promise ? detail.then(send) : send(detail));
      }
      server.send(raw);
    });
  });
  return asked;
}
/** Opens the page on Limits. */
export async function openUsagePage(app: Page) {
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'usage');
  return app.locator('#s-usage');
}
