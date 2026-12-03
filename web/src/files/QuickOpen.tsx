// Ticket 821: ⌘P finds a file of the shown session's folder by part of its name and opens its file tab. The names come
// from the core's `files_search` with `names` (it leaves ignored files out); the look is the palette's (`.palette`).
import { PLAIN } from '../plainText';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { label, type Bindings } from '../keys';
import type { Key } from '../i18n';
import { pageFocus } from '../pane/browser/view/bridge';
import { on } from './api';
import { baseName, openFileAt } from './open';

type T = (key: Key, args?: Record<string, string | number>) => string;
type Ask = { root: string; machine?: string; q: string };
type Found = Ask & { paths: string[]; more: boolean; failed?: boolean; skipped?: string[] };
const same = (a: Ask | null, b: Ask | null) => !!a && !!b && a.root === b.root && a.machine === b.machine && a.q === b.q;

const SHOWN = 50;
const WAIT_MS = 100; // one core walk per pause in typing, not per key

/** The name itself (with or without its extension) first, then a name that starts with the query, then one that holds
 *  it, then a match in the folder part only; inside one tier the shorter path, then A to Z. */
export function rankPaths(paths: string[], query: string): string[] {
  const q = query.toLowerCase();
  const tier = (p: string) => {
    const n = baseName(p).toLowerCase();
    return n === q || n.replace(/\.[^.]*$/, '') === q ? 0 : n.startsWith(q) ? 1 : n.includes(q) ? 2 : 3;
  };
  return [...paths].sort((a, b) => tier(a) - tier(b) || a.length - b.length || a.localeCompare(b));
}

export function QuickOpen({ core, root, machine, bindings, onClose, t }: { core: CoreClient; root: string | null; machine?: string; bindings: Bindings; onClose: () => void; t: T }) {
  const [q, setQ] = useState('');
  const [sel, setSel] = useState(0);
  const [found, setFound] = useState<Found | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const back = useRef<Element | null>(document.activeElement);
  const query = q.trim();
  // One search out at a time, as Search: a remote one holds one of the window's 4 request slots for a whole SSH round
  // trip. A reply for an older ask is kept (`shown` drops it) and the newest ask goes next.
  const want = useRef<Ask | null>(null);
  const flight = useRef(false);
  const send = () => {
    const ask = want.current;
    if (!ask || flight.current) return;
    flight.current = true;
    const done = (f: Found) => {
      flight.current = false;
      setFound(f);
      if (!same(ask, want.current)) send();
    };
    core.request(on(ask.machine, { op: 'files_search', root: ask.root, query: ask.q, path: '', names: true })).then(
      (r) => {
        const m = r as { matches?: { path: string }[]; truncated?: boolean; skipped_ignore_files?: string[] };
        done({ ...ask, paths: rankPaths((m.matches ?? []).map((x) => x.path), ask.q).slice(0, SHOWN), more: !!m.truncated || (m.matches?.length ?? 0) > SHOWN, skipped: m.skipped_ignore_files });
      },
      () => done({ ...ask, paths: [], more: false, failed: true }),
    );
  };
  useEffect(() => {
    if (!root || !query) return;
    const timer = setTimeout(() => ((want.current = { root, machine, q: query }), send()), WAIT_MS);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [core, root, query, machine]);
  const shown = found && same(found, root ? { root, machine, q: query } : null) ? found : null;
  const list = shown?.paths ?? [];
  useLayoutEffect(() => {
    input.current?.focus();
    const prev = back.current;
    return () => (prev as HTMLElement | null)?.focus?.();
  }, []);
  useEffect(() => {
    document.getElementById(`qo-${sel}`)?.scrollIntoView({ block: 'nearest' });
  }, [sel]);
  // As the palette: Esc (wherever focus is) and a press outside close it, registered in a layout effect via ref so
  // lazy Suspense mounts and snapshot re-renders never leave an unguarded gap for Esc.
  const box = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useLayoutEffect(() => {
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && !e.isComposing && (e.stopPropagation(), pageFocus(true), close.current());
    const away = (e: PointerEvent) => !box.current?.contains(e.target as Node) && close.current();
    window.addEventListener('keydown', esc, true);
    document.addEventListener('pointerdown', away, true);
    return () => (window.removeEventListener('keydown', esc, true), document.removeEventListener('pointerdown', away, true));
  }, []);
  const open = (p?: string) => {
    if (!p || !root) return;
    pageFocus(false);
    onClose();
    setTimeout(() => openFileAt(root, p), 0); // after focus returns, so the file tab takes it
  };
  const searchKey = bindings['search.open']?.[0];
  const empty = !root ? t('quickOpen.noFolder') : !query ? t('quickOpen.type') : shown?.failed ? t('quickOpen.failed') : shown && !list.length ? [t('quickOpen.none', { q: query }), searchKey && t('quickOpen.searchText', { key: label(searchKey, bindings) })].filter(Boolean).join(' ') : '';
  return (
    <div ref={box} className="palette glass" role="dialog" aria-modal="true" aria-label={t('settings.kbd.cmd.files.quickOpen')}>
      <input {...PLAIN}
        ref={input}
        role="combobox"
        aria-label={t('quickOpen.search')}
        aria-expanded="true"
        aria-controls="quick-open-list"
        aria-activedescendant={list[sel] ? `qo-${sel}` : undefined}
        placeholder={t('quickOpen.type')}
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="off"
        spellCheck={false}
        value={q}
        onChange={(e) => (setQ(e.target.value), setSel(0))}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === 'ArrowDown') (e.preventDefault(), setSel((s) => Math.min(s + 1, list.length - 1)));
          else if (e.key === 'ArrowUp') (e.preventDefault(), setSel((s) => Math.max(s - 1, 0)));
          else if (e.key === 'Enter') (e.preventDefault(), open(list[sel]));
        }}
      />
      <ul id="quick-open-list" role="listbox" aria-label={t('quickOpen.list')}>
        {list.map((p, i) => {
          const dir = p.slice(0, p.length - baseName(p).length).replace(/\/$/, '');
          return (
            <li key={p} id={`qo-${i}`} role="option" aria-selected={i === sel} data-path={p} onMouseEnter={() => setSel(i)} onClick={() => open(p)}>
              <span>{baseName(p)}</span>
              {dir && <span className="branch" data-tip={dir} data-tip-clip="">{dir}</span>}
            </li>
          );
        })}
        {empty && (
          <li role="status" className="empty" style={{ color: 'var(--muted)', cursor: 'default' }}>
            {empty}
          </li>
        )}
        {/* Round 2: the core leaves a folder out when its .gitignore is not applied; the Search panel's note says which. */}
        {!!shown?.skipped?.length && (
          <li role="note" className="empty" title={shown.skipped.join('\n')} style={{ color: 'var(--muted)', cursor: 'default' }}>
            {t('mw.search.gitignore', { names: shown.skipped.join(', ') })}
          </li>
        )}
        {shown?.more && (
          <li role="status" className="empty" style={{ color: 'var(--muted)', cursor: 'default' }}>
            {t('quickOpen.more')}
          </li>
        )}
      </ul>
    </div>
  );
}
