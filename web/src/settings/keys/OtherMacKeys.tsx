// Settings > Keyboard, first card: how the shortcuts of each linked Mac differ, and one press that takes the whole set.
// Mockup: docs/internal/settings/shortcuts-from-other-mac-1228.html.
import { useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../../api';
import type { Key } from '../../i18n';
import { label, type Bindings } from '../../keys';
import { livePluginKeys } from '../../plugins/commands';
import { keysStored, liveBindings, saveKeys, type Settings } from '../../settings';
import { push as pushUndo, UndoSaid } from '../../undo/store';
import { linkedMacs, plan, readMac, type Mac, type MacRow, type Plan } from './otherMac';
import { Caps } from './Recorder';
import './other-mac.css';

type T = (key: Key, args?: Record<string, string | number>) => string;
type Group = { id: string; ids: string[] };
type Props = {
  t: T;
  core: CoreClient;
  own: Bindings;
  plugins: Bindings;
  /** The page's commands, in its order. */
  order: string[];
  /** Rows of several commands that move together (the nine tab keys), and a group's binding for its i-th command. */
  groups: Group[];
  spread: (group: Group, binding: string, i: number) => string;
  titleOf: (id: string) => string;
  update: (patch: Partial<Settings>) => void;
};

export function OtherMacKeys({ t, core, own, plugins, order, groups, spread, titleOf, update }: Props) {
  const [macs, setMacs] = useState<Mac[]>([]);
  const [open, setOpen] = useState<string[]>([]);
  const [failed, setFailed] = useState<Record<string, 'moved' | 'failed' | undefined>>({});
  const live = useRef({ own, plugins, order });
  live.current = { own, plugins, order };
  const alive = useRef(true);
  const busy = useRef(false);
  const card = useRef<HTMLDivElement>(null);
  const refocus = useRef(false);
  const put = (m: Mac) => alive.current && setMacs((all) => all.map((x) => (x.mac === m.mac ? m : x)));
  useEffect(() => {
    alive.current = true;
    // Read once when the page opens. A Mac shows nothing until it has answered.
    void linkedMacs(core).then((all) => alive.current && (setMacs(all), all.forEach((m) => void readMac(core, m).then(put))), () => {});
    return () => void (alive.current = false);
  }, [core]);
  useEffect(() => {
    if (!refocus.current) return;
    refocus.current = false;
    (card.current?.querySelector('button') ?? document.querySelector<HTMLElement>('.settings .phd [tabindex="-1"]'))?.focus({ preventScroll: true });
  });
  const planOf = (m: Mac, now = live.current) => plan(m.copy, now.own, now.plugins, now.order);
  /** Everything that the user's yes was about. */
  const seal = (m: Mac, now = live.current) => JSON.stringify([m, now.own, now.plugins, planOf(m, now)]);

  const use = async (m: Mac) => {
    if (busy.current) return;
    busy.current = true;
    const shown = seal(m);
    // The answer takes time: the list, the machine behind the name, the own keys and the plugin keys are all read again.
    const again = await linkedMacs(core, m.mac).then(([x]) => (x ? readMac(core, x) : { ...m, say: 'offline' as const }), () => ({ ...m, say: 'unsure' as const }));
    busy.current = false;
    if (!alive.current) return;
    const say = (why?: 'moved' | 'failed') => setFailed((f) => ({ ...f, [m.mac]: why }));
    if (seal(again) !== shown) return put(again), (refocus.current = !!again.say), say('moved');
    const was = live.current.own;
    if (!keysStored(was)) return say('moved');
    const ran = JSON.stringify(livePluginKeys());
    const { set, stop } = planOf(again);
    if (stop || !saveKeys(set)) return say('failed');
    say();
    refocus.current = true;
    update({ bindings: set });
    const undo = () => {
      // The old set must not write over another window's change, nor take a key that a plugin got since.
      if (liveBindings() !== set || !keysStored(set) || JSON.stringify(livePluginKeys()) !== ran) throw new UndoSaid(t('settings.mac.undoEdit'));
      if (!saveKeys(was)) throw new UndoSaid(t('settings.mac.undoFail'));
      update({ bindings: was });
    };
    pushUndo({ label: t('settings.mac.done', { mac: m.mac }), undo });
  };

  /** The nine tab keys (and their like) are one row while all of them change together. */
  const grouped = ({ rows, now, next }: Plan) =>
    groups.reduce<MacRow[]>((list, g) => {
      const agree = (all: Bindings) => g.ids.every((id, i) => (all[id] ?? []).join() === (all[g.ids[0]!] ?? []).map((b) => spread(g, b, i)).join());
      const first = list.findIndex((r) => r.id === g.ids[0]);
      if (first < 0 || !g.ids.every((id) => list.some((r) => r.id === id && r.note === list[first]!.note)) || !agree(now) || !agree(next)) return list;
      return list.flatMap((r, i) => (i === first ? [{ ...r, ...g }] : g.ids.includes(r.id) ? [] : [r]));
    }, rows);
  const caps = (r: MacRow, keys: string[], all: Bindings) =>
    keys.length ? keys.map((b, i) => (
      <span key={b}>
        {i > 0 && <span className="kor dim"> {t('settings.kbd.or')} </span>}
        <Caps binding={b} bindings={all} jump={r.ids.length === 9} arrows={r.ids.length === 4} />
      </span>
    )) : t('settings.keys.none');

  const view = (m: Mac) => {
    const p = m.say || m.copy === undefined ? null : planOf(m);
    const say = m.say ?? (p?.stop?.why === 'form' ? 'form' : null);
    if (say) return <div key={m.mac} data-mac={m.mac} className="kmac-head"><p>{t(`settings.mac.${say}`, { mac: m.mac })}</p></div>;
    const rows = p ? grouped(p) : [];
    if (!p || !rows.length) return null;
    const on = open.includes(m.mac);
    const word = t(on ? 'settings.mac.close' : 'settings.mac.review');
    const why = failed[m.mac];
    return (
      <div key={m.mac} data-mac={m.mac}>
        <div className="kmac-head">
          <b>{t(rows.length === 1 ? 'settings.mac.diff.one' : 'settings.mac.diff.other', { n: rows.length, mac: m.mac })}</b>
          <button className="btn" aria-expanded={on} aria-label={`${word}, ${m.mac}`} onClick={() => setOpen(on ? open.filter((x) => x !== m.mac) : [...open, m.mac])}>{word}</button>
        </div>
        {on && rows.map((r) => (
          <div key={r.id} data-row={r.id} className="kmac-row">
            <div className="kmac-t">
              <span>{titleOf(r.id)}</span>
              {r.note && <small>{t(`settings.mac.${r.note}`)}</small>}
            </div>
            <div className="kmac-k">
              <span>{t('settings.mac.now')} {caps(r, r.now, p.now)}</span>
              <span aria-hidden="true">→</span>
              <span>{m.mac} {caps(r, r.next, p.next)}{r.note === 'mine' && ` ${t('settings.mac.default')}`}</span>
            </div>
          </div>
        ))}
        {on && p.skipped > 0 && <p className="kmac-foot">{t(p.skipped === 1 ? 'settings.mac.skipped.one' : 'settings.mac.skipped.other', { n: p.skipped })}</p>}
        {on && (
          <div className="kmac-acts">
            <span role="alert">{p.stop ? t(`settings.mac.${p.stop.why}`, 'key' in p.stop ? { key: label(p.stop.key) } : {}) : why && t(`settings.mac.${why}`)}</span>
            {/* WebKit does not focus a pressed button; the line that a press may show belongs to it. */}
            {!p.stop && <button className="btn pri" onClick={(e) => (e.currentTarget.focus({ preventScroll: true }), void use(m))}>{t('settings.mac.use', { mac: m.mac })}</button>}
          </div>
        )}
      </div>
    );
  };
  const shown = macs.map(view).filter(Boolean);
  return shown.length ? <div ref={card} className="scard kmac">{shown}</div> : null;
}
