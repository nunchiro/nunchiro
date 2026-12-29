// Ticket 1048: the Context widget, the context fill of the session in view: one bar in parts, the model, the rows of
// Claude's table. The total stands in the heading of the Inspector's section (`contextHead`), so not again here. The section reads it as the composer's ring does (useSessionContext: 30 s cache, read again at a
// turn end). Shape after T3 Code's ContextWindowMeter (percent, then used / window) and Orca's context ring (red at 90%);
// yellow from 80% as the status bar's usage (chrome/UsageBlock.tsx tone).
// Ticket 1059: Show breakdown (never automatic) types /context into an idle local Claude; the core reads the table Claude
// writes to its transcript and sends it with the context read.
import { useState } from 'react';
import type { ContextBreakdown, CoreClient, SessionContext } from '../api';
import { contextScale, forgetContext, readsContext } from '../chat/ContextRing';
import { useOlderRemoteChat } from '../chat/remoteFallback';
import { lineError } from '../errors';
import { tipped } from '../inspector/Parts';
import type { T } from '../i18n';
import { waitsFor } from '../schedule/cutText';
import { status, type Session } from '../types';
import './context-widget.css';

/** "359.9K", "1M", "812": one decimal, as Claude Desktop writes the counts. */
export const count = (n: number) => (n >= 1_000_000 ? `${Math.round(n / 100_000) / 10}M` : n >= 1000 ? `${Math.round(n / 100) / 10}K` : String(n));
const tone = (pct: number) => (pct >= 90 ? ' bad' : pct >= 80 ? ' warn' : '');
/** A computed limit, in two digits: "390K". */
const about = (n: number) => {
  const step = 10 ** (Math.floor(Math.log10(n)) - 1);
  return count(Math.round(n / step) * step);
};
type Known = Extract<SessionContext, { type: 'session_context' }>;
const top = (t: T, v: Known) => {
  const { limit } = contextScale(v);
  return limit ? t('shell.context.about', { n: about(limit) }) : count(v.window);
};
const amount = (t: T, v: Known) => `${count(v.used)} / ${top(t, v)}`;
/** The section's head: the main number with its scale, coloured near the limit. */
export function contextHead(t: T, v: Known): { text: string; tone?: 'need' | 'fail' } {
  const pct = contextScale(v).pct;
  return { text: `${Math.round(pct)}% · ${amount(t, v)}`, tone: pct >= 90 ? 'fail' : pct >= 80 ? 'need' : undefined };
}
/** Claude's table also lists what is not in use; the bar shows only what is. */
const FREE = /^free space$/i;
const BUFFER = /^autocompact buffer$/i;
const MEMORY = /^memory files$/i;
const COLOURS = ['--light-run', '--tool-mcp', '--tool-plugin', '--tool-skill', '--light-done', '--light-warn'];
type Row = ContextBreakdown['rows'][number];
/** The rows as drawn: the largest first, then memory with the buffer as one row that keeps both numbers. A name we do not
 *  know stays a row of its own. `used`: what the bar shows of it. */
const drawn = (t: T, rows: Row[]) => {
  const pair = rows.some((r) => MEMORY.test(r.label)) ? rows.filter((r) => MEMORY.test(r.label) || BUFFER.test(r.label)) : [];
  const both = pair.length > 1 ? pair : [];
  const sum = (of: Row[], key: 'tokens' | 'pct') => of.reduce((n, r) => n + r[key], 0);
  const used = (r: Row) => (BUFFER.test(r.label) ? 0 : r.tokens);
  const single = rows.filter((r) => !FREE.test(r.label) && !both.includes(r)).sort((a, b) => b.tokens - a.tokens);
  return [
    ...single.map((r, i) => ({ ...r, used: used(r), colour: BUFFER.test(r.label) ? '--muted' : COLOURS[i % COLOURS.length], of: [] as Row[] })),
    ...(both.length ? [{ label: t('shell.context.memory'), tokens: sum(both, 'tokens'), pct: Math.round(sum(both, 'pct') * 10) / 10, used: sum(both.filter(used), 'tokens'), colour: '--muted', of: both }] : []),
  ];
};
const numbers = (rows: Row[]) => rows.map((r) => `${r.label} ${count(r.tokens)}`);

export function ContextWidget({ core, session, value, t }: { core: CoreClient; session: Session | null; /** The section's reading: its heading shows the total. */ value: SessionContext | null; t: T }) {
  const olderRemote = useOlderRemoteChat(session?.id);
  const acp = session?.kind === 'acp';
  const why = !session
    ? t('shell.context.none')
    : !readsContext(session)
      ? t('shell.context.agent')
      : olderRemote
        ? t('shell.context.remote')
        : value?.type === 'session_model'
          ? t('shell.context.noWindow', { model: value.model })
          : value?.type === 'unknown' || (value?.type === 'session_context' && value.window <= 0)
            ? t(acp ? 'shell.context.agent' : 'shell.context.noTurn')
            : null;
  const known = value?.type === 'session_context' && value.window > 0 ? value : null;
  const scale = known ? contextScale(known) : null;
  const pct = scale ? Math.round(scale.pct) : 0;
  const [fresh, setFresh] = useState<{ id: string; value: ContextBreakdown } | null>(null);
  const [asked, setAsked] = useState<{ id: string; error?: unknown } | null>(null);
  const mine = fresh && fresh.id === session?.id ? fresh.value : undefined;
  const breakdown = mine && (!known?.breakdown || mine.at > known.breakdown.at || (mine.at === known.breakdown.at && !mine.rows.length)) ? mine : known?.breakdown;
  const rows = drawn(t, breakdown?.rows ?? []);
  const parts = rows.filter((r) => r.used > 0);
  const sum = parts.reduce((n, r) => n + r.used, 0);
  const asking = asked && asked.id === session?.id ? asked : null;
  const reading = !!asking && !asking.error;
  const state = session ? status(session) : null;
  const reason = !session || session.kind !== 'claude' || session.machine ? t('shell.context.onlyClaude') : state === 'waiting' ? t('shell.context.asking') : state !== 'idle' ? t('shell.context.idle') : null;
  const show = async () => {
    if (!session) return;
    const id = session.id;
    const before = breakdown?.at ?? 0;
    setAsked({ id });
    try {
      await core.sessionContext(id, true);
      forgetContext(core, id);
      // Claude writes its answer just after the command runs: read it again (no second send) for up to 15 s.
      for (let i = 0; i < 15; i++) {
        await new Promise((r) => setTimeout(r, 1000));
        const v = await core.sessionContext(id).catch(() => null);
        const b = v?.type === 'session_context' ? v.breakdown : undefined;
        if (b && b.at > before) return setFresh({ id, value: b }), setAsked(null);
      }
      // The previous time, not now: a table Claude writes later is newer and replaces this "could not read".
      setFresh({ id, value: { at: before, rows: [] } });
      setAsked(null);
    } catch (error) {
      setAsked({ id, error });
    }
  };
  return (
    <section className="ctxw" aria-label={t('shell.context.source')}>
      {why ? (
        <p className="ctxw-why">{why}</p>
      ) : known ? (
        <>
          <div {...tipped(t('shell.context.source'), ...numbers(breakdown?.rows.filter((r) => FREE.test(r.label)) ?? []))} className={`ctxw-bar${tone(scale!.pct)}`} role="meter" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} aria-label={t('chat.context', { used: count(known.used), window: top(t, known) })}>
            {parts.length ? parts.map((r, i) => <i key={i} style={{ width: `${(r.used / sum) * pct}%`, background: `var(${r.colour})` }} />) : <i style={{ width: `${pct}%` }} />}
          </div>
          {(known.model || scale!.limit) && (
            <span className="ctxw-line">
              {known.model && <span className="ctxw-model">{known.model}</span>}
              {scale!.limit && (
                <span className="ctxw-window">
                  {count(known.used)} / {count(known.window)}
                </span>
              )}
            </span>
          )}
          {breakdown &&
            (breakdown.rows.length ? (
              <ul className="ctxw-rows">
                {rows.map((r, i) => (
                  <li key={i} {...tipped(t('shell.context.scale', { pct: r.pct, window: count(known.window) }), ...numbers(r.of))}>
                    <i className="ctxw-dot" style={{ background: `var(${r.colour})` }} aria-hidden="true" />
                    <span>{r.label}</span>
                    <span className="ctxw-n">{count(r.tokens)}</span>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="ctxw-why" role="alert">{t('shell.context.unread')}</p>
            ))}
          {!acp && (
            <>
              <div className="ctxw-last">
                {!!breakdown?.rows.length && <small className="ctxw-asof">{t('shell.context.asOf', { time: new Date(breakdown.at).toLocaleTimeString(document.documentElement.lang || undefined, { hour: 'numeric', minute: '2-digit' }) })}</small>}
                <button type="button" className="btn sm ctxw-show" {...waitsFor(reason ?? undefined, () => void (reading || show()))} {...(reading && { 'aria-disabled': true /* not disabled: it keeps the focus and its tooltip */ })} {...(!reason && breakdown && { 'data-tip': t('shell.context.note'), 'aria-description': t('shell.context.note') })}>
                  {reading ? t('shell.context.reading') : breakdown ? t('shell.context.refresh') : t('shell.context.show')}
                </button>
              </div>
              {!breakdown && <small className="ctxw-note">{t('shell.context.note')}</small>}
            </>
          )}
          {asking?.error ? (
            <p className="ctxw-why" role="alert">
              {lineError(t, asking.error)}
            </p>
          ) : null}
        </>
      ) : null}
    </section>
  );
}
