// Settings > Keyboard > Hints: a mock window with the labels the current alphabet and kind keys give. It answers keys like
// the real hint layer (Hints.tsx): type a label to open its target, Shift + a kind key keeps one kind, Backspace steps
// back, Esc starts over. A label's first key is blue-or-orange by role: orange for the kind key that starts a project,
// session or tab label, blue for every hint letter.
import type { KeyboardEvent } from 'react';
import type { Key } from '../../i18n';
import { Icon, type IconName } from '../../icons/Icon';
import { composing } from '../../keys';
import { assign, DRAWN, KINDS, soleTarget, typedKey, type HintItem, type HintKeys, type Kind } from '../../hintLabels';

type T = (key: Key, args?: Record<string, string | number>) => string;
type Area = 'il' | 'ir' | 'side' | 'tabs' | 'term' | 'cx';
type Mock = { item: HintItem; text: string; area: Area; icon?: IconName };

/** What the preview shows: one kind only, the letters typed so far, and the target the last label opened. */
export type PreviewView = { only: Kind | null; typed: string[]; hit: number };
export const IDLE: PreviewView = { only: null, typed: [], hit: -1 };

// Order inside a kind follows the real tree: projects by row, a session and its tab share one slot.
const MOCK: Mock[] = [
  ...(['project', 'file-directory', 'search'] as const).map((icon, i): Mock => ({ item: { kind: 'left', order: i, region: 'left' }, text: ['Projects', 'Files', 'Search'][i], area: 'il', icon })),
  ...(['terminal', 'browser', 'gear'] as const).map((icon, i): Mock => ({ item: { kind: 'right', order: 10 + i, region: 'right' }, text: ['Terminal', 'Browser', 'Settings'][i], area: 'ir', icon })),
  { item: { kind: 'project', order: 0 }, text: 'nunchiro', area: 'side' },
  { item: { kind: 'session', order: 0 }, text: 'api-server', area: 'side' },
  { item: { kind: 'session', order: 1 }, text: 'login-page', area: 'side' },
  { item: { kind: 'project', order: 1 }, text: 'lumen', area: 'side' },
  { item: { kind: 'session', order: 2 }, text: 'docs', area: 'side' },
  ...['api-server', 'login-page', 'docs'].map((text, i): Mock => ({ item: { kind: 'tab', order: i }, text, area: 'tabs' })),
  { item: { kind: 'path', order: 30 }, text: 'web/src/login.tsx:42', area: 'term' },
  { item: { kind: 'url', order: 31 }, text: 'https://localhost:5173', area: 'term' },
  { item: { kind: 'hash', order: 32 }, text: 'a18e1fc14', area: 'term' },
  { item: { kind: 'pane', order: 33 }, text: 'zsh', area: 'term' },
  { item: { kind: 'other', order: 20, region: 'composer' }, text: 'Send', area: 'cx' },
];
const PREFIXED: Kind[] = ['project', 'session', 'tab'];
const ICON_AREA: Area[] = ['il', 'ir'];

export function HintPreview({ t, keys, view, onView }: { t: T; keys: HintKeys; view: PreviewView; onView: (v: PreviewView) => void }) {
  const items = MOCK.map((m) => m.item);
  const all = assign(items, keys);
  const labels = view.only ? assign(items, keys, view.only) : all;
  const typedKey_ = view.typed.join(' ');
  const shown = (i: number) => labels[i].length > 0 && labels[i].join(' ').startsWith(typedKey_);
  const nameOf = (i: number) => (ICON_AREA.includes(MOCK[i].area) ? t(`settings.keys.kind_${MOCK[i].item.kind}` as Key) : MOCK[i].text);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    // As the real layer: only a composing input method (isComposing) and a chord with ⌘ ⌃ ⌥ are skipped. keyCode 229 is not
    // a reason: macOS sends it for every key a Korean input source handles, and typedKey reads those by their QWERTY key.
    if (composing(e.nativeEvent) || e.metaKey || e.ctrlKey || e.altKey) return;
    const busy = view.only || view.typed.length || view.hit >= 0;
    if (e.key === 'Escape') {
      if (!busy) return;
      e.preventDefault();
      e.stopPropagation();
      return onView(IDLE);
    }
    if (e.key === 'Backspace') {
      e.preventDefault();
      return onView(view.typed.length ? { ...view, typed: view.typed.slice(0, -1), hit: -1 } : { ...view, only: null, hit: -1 });
    }
    const k = typedKey(e.nativeEvent);
    // Shift + a kind key is a filter, never a label key (as in Hints.tsx); with no target of that kind it does nothing.
    const kind = e.shiftKey && !view.only && !view.typed.length ? KINDS.find((x) => keys.kinds[x] === k) : undefined;
    if (kind && !items.some((it) => it.kind === kind)) return;
    if (!kind && !DRAWN.has(k)) return;
    e.preventDefault();
    if (e.repeat) return;
    if (kind) {
      const sole = soleTarget(items, kind);
      return onView(sole !== null ? { only: null, typed: [], hit: sole } : { only: kind, typed: [], hit: -1 });
    }
    const next = [...view.typed, k];
    const at = labels.findIndex((l) => l.join(' ') === next.join(' '));
    if (at >= 0) return onView({ only: null, typed: [], hit: at });
    // A letter no label starts with changes nothing, as in the real layer.
    if (labels.some((l) => l.join(' ').startsWith(`${next.join(' ')} `))) onView({ ...view, typed: next, hit: -1 });
  };

  const label = (i: number) => {
    if (!shown(i)) return null;
    const first = PREFIXED.includes(MOCK[i].item.kind) && !view.only;
    return (
      <span className="hl" data-hint-kind={MOCK[i].item.kind}>
        {labels[i].map((c, j) => (
          <span key={j} className={`${j === 0 && first ? 'kd' : 'lt'}${j < view.typed.length ? ' dim' : ''}`}>
            {c}
          </span>
        ))}
      </span>
    );
  };
  const cell = (area: Area) =>
    MOCK.flatMap((m, i) => (m.area !== area ? [] : [{ m, i }])).map(({ m, i }) =>
      ICON_AREA.includes(area) ? (
        <span key={i} className="ic" data-hit={view.hit === i || undefined} title={nameOf(i)}>
          <Icon name={m.icon!} size={14} />
          {label(i)}
        </span>
      ) : (
        <span key={i} className="t" data-hit={view.hit === i || undefined} data-session={area === 'side' && m.item.kind === 'session' ? '' : undefined} title={m.text}>
          {label(i)}
          <span>{m.text}</span>
        </span>
      ),
    );
  const status = view.hit >= 0 ? t('settings.kbd.pvHit', { name: nameOf(view.hit) }) : view.typed.length ? t('settings.kbd.pvType', { typed: view.typed.join('') }) : view.only ? t('settings.kbd.pvOnly', { kind: t(`settings.keys.kind_${view.only}` as Key) }) : t('settings.kbd.pvAll');
  const busy = !!(view.only || view.typed.length || view.hit >= 0);
  return (
    <div className="try">
      <div className="try-hd">
        <HintLegend t={t} />
        <span className="kt">
          <span className="then" role="status" data-preview-status>
            {status}
          </span>
          {busy && (
            <button type="button" className="btn q sm" onClick={() => (onView(IDLE), document.querySelector<HTMLElement>('[data-preview]')?.focus())}>
              {t('settings.kbd.pvShowAll')}
            </button>
          )}
        </span>
      </div>
      {/* data-hint-skip: the live hint layer would otherwise label this mock window and, on the drawing, each of its keys. */}
      <div className="hp" tabIndex={0} data-hint-skip role="group" aria-label={t('settings.kbd.pvAria')} data-preview onKeyDown={onKeyDown}>
        <div className="c">{cell('il')}</div>
        <div className="s">{cell('side')}</div>
        <div className="m">
          <div className="tb">{cell('tabs')}</div>
          <div className="tm">{cell('term')}</div>
          <div className="cx">{cell('cx')}</div>
        </div>
        <div className="c">{cell('ir')}</div>
      </div>
    </div>
  );
}

/** What the two colours mean, on the preview and on the keyboard drawing. */
export function HintLegend({ t }: { t: T }) {
  return (
    <span className="leg">
      <span>
        <i className="dot" aria-hidden /> {t('settings.kbd.legendLetter')}
      </span>
      <span>
        <i className="dot k" aria-hidden /> {t('settings.kbd.legendKind')}
      </span>
    </span>
  );
}
