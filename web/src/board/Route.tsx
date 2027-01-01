import { useEffect, useRef, useState } from 'react';
import type { Account, AccountAgent, CoreClient } from '../api';
import { lineError } from '../errors';
import type { Session } from '../types';
import type { T } from './Board';
import type { Card } from './model';
import { cardAgent } from './tasks';

type Fact<T> = { value: T; by: 'core' | 'lead' | 'owner' | 'seat' };
interface Brief {
  route_line: Fact<string>;
  review_stale: Fact<boolean>;
  review_pending: Fact<boolean>;
  review_pin: AccountAgent | null;
  waiting: Fact<string> | null;
  outcome: Fact<string> | null;
  blocked: Fact<{ id: string; title: string; stage: string }>[];
  lineage: { item: string; session: string | null; parent: string | null; label: string }[];
}
type Props = { t: T; core: CoreClient; card: Card; sessions: ReadonlyMap<string, Session> };
const read = async (core: CoreClient, id: string) =>
  (await core.request({ op: 'board_brief', id }) as { briefing: Brief }).briefing;

export function Route({ t, core, card, sessions }: Props) {
  const [menu, setMenu] = useState(false);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [undo, setUndo] = useState<{ previous: AccountAgent | null; kind: AccountAgent }>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const container = useRef<HTMLDivElement>(null);
  const session = sessions.get(card.route_session ?? '');
  useEffect(() => {
    if (!menu) return;
    let active = true;
    void core.accounts().then(r => active && setAccounts(r.accounts), e => active && setError(lineError(t, e)));
    const outside = (e: PointerEvent) => { if (!container.current?.contains(e.target as Node)) setMenu(false); };
    document.addEventListener('pointerdown', outside);
    return () => { active = false; document.removeEventListener('pointerdown', outside); };
  }, [menu, core, t]);
  if (card.source !== 'item') return null;
  const kind = session?.kind;
  const available = accounts.filter(a => a.agent === kind && a.signed_in !== 'no' && (a.default ? !!session?.account : a.label !== session?.account));
  const run = async (op: () => Promise<unknown>) => {
    setBusy(true);
    setError('');
    try { await op(); setMenu(false); trigger.current?.focus(); }
    catch (e) { setError(lineError(t, e)); }
    finally { setBusy(false); }
  };
  const pin = async (next: AccountAgent | null, expected: AccountAgent | null) => {
    await core.request({ op: 'board_pin', id: card.id, kind: next, expected });
  };
  return <div ref={container} className="boardRoute" onPointerDown={e => { if ((e.target as HTMLElement | null)?.closest('button, .routeMenu')) e.stopPropagation(); }}
    onBlur={e => { if (e.relatedTarget && !e.currentTarget.contains(e.relatedTarget)) setMenu(false); }}
    onKeyDown={e => { e.stopPropagation(); if (e.key === 'Escape') { setMenu(false); trigger.current?.focus(); } }}>
    <div className="routeLine"><span title={card.route_line}>{card.route_line || cardAgent(session)}</span>
      {card.item_status !== 'done' && card.item_status !== 'dropped' && <button type="button" ref={trigger} aria-expanded={menu} onClick={() => setMenu(!menu)}>{t('board.brief.change')}</button>}
    </div>
    {menu && <div className="routeMenu">
      {session && (kind === 'claude' || kind === 'codex') && <>
        <strong>{t('board.brief.continue')}</strong>
        {available.map(a => <button type="button" disabled={busy} key={a.id} onClick={() => void run(() =>
          core.request({ op: 'agent_failover', id: session.id, account: a.default ? '' : a.label }))}>{a.label}</button>)}
        {!available.length && <span className="dim">{t('board.brief.none')}</span>}
      </>}
      <strong>{t('board.brief.always')}</strong>
      {(['claude', 'codex'] as const).map(k => <button type="button" disabled={busy} key={k} onClick={() => void run(async () => {
        const previous = (await read(core, card.id)).review_pin;
        await pin(k, previous);
        setUndo({ previous, kind: k });
      })}>{k}</button>)}
    </div>}
    {undo && <div role="status">{t('board.brief.pinned')} · {undo.kind} <button type="button" disabled={busy}
      onClick={() => void run(async () => { await pin(undo.previous, undo.kind); setUndo(undefined); })}>{t('board.brief.undo')}</button></div>}
    {error && <span role="alert">{error}</span>}
  </div>;
}

function useBrief({ t, core, card }: Omit<Props, 'sessions'>) {
  const [brief, setBrief] = useState<Brief>();
  const [error, setError] = useState('');
  useEffect(() => {
    let active = true;
    void read(core, card.id).then(b => { if (active) { setBrief(b); setError(''); } }, e => active && setError(lineError(t, e)));
    return () => { active = false; };
  }, [core, card.id, card.updated_at, card.review_stale, card.review_pending, t]);
  return { brief, error };
}

/** The worker's result from a core that sends no `result` with the card. */
export function BriefResult(props: Omit<Props, 'sessions'>) {
  const words = useBrief(props).brief?.outcome?.value;
  return words ? <div className="wd-claim"><b>{props.t('board.story.claimed')}</b><p>{words}</p></div> : null;
}

export function CoreBrief({ t, core, card, sessions, open, jump }: Props & { open: (id: string) => void; jump: (id: string) => void }) {
  const { brief, error } = useBrief({ t, core, card });
  if (error) return <p role="alert">{error}</p>;
  if (!brief) return null;
  const badge = (fact: Fact<unknown>) => <small data-by={fact.by}>{t(`board.brief.${fact.by}`)}</small>;
  return <section className="boardFacts">
    {brief.route_line.value && <div>{badge(brief.route_line)} {brief.route_line.value}</div>}
    {brief.review_stale.value && <div>{badge(brief.review_stale)} {t('board.brief.stale')}</div>}
    {brief.review_pending.value && <div>{badge(brief.review_pending)} {t('board.brief.pending')}</div>}
    {brief.blocked.map(f => <div key={f.value.id}>{badge(f)} {t(f.value.stage === 'missing' ? 'board.brief.missing' : 'board.brief.blocked')} · {f.value.title}</div>)}
    {brief.waiting?.value && <div>{badge(brief.waiting)} {brief.waiting.value}</div>}
    {!!brief.lineage.length && <div className="boardLineage"><strong>{t('board.brief.lineage')}</strong>
      {brief.lineage.map(h => <button type="button" key={h.session ?? h.item} disabled={!!h.session && !sessions.has(h.session)}
        onClick={() => h.session ? open(h.session) : jump(h.item)}>
        {h.parent && <span className="dim">{sessions.get(h.parent)?.label ?? h.parent} → </span>}{h.label}
      </button>)}
    </div>}
  </section>;
}
