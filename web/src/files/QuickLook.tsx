// Quick Look (Space on a file in Files): a floating preview over the workspace. No column moves or resizes. The file is
// shown by the same viewer as a file tab (FileView), read only. It resizes from all 8 edges and corners, offers a
// Default / Large preset and a size lock, and keeps its size as a share of the window (quickLookSize.ts).
import { useContext, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { createPortal } from 'react-dom';
import type { CoreClient } from '../api';
import { outsideRoot } from '../artifacts/host';
import { Icon } from '../icons/Icon';
import { Tr } from '../i18n';
import { FileView } from './FileView';
import { QUOTED_EVENT } from '../chat/quote';
import './quicklook.css';
import { clampPx, EDGES, grow, MIN_H, MIN_W, presetOf, PRESETS, ratioOf, readPref, sizePx, writePref, type Edge, type Preset, type QlPref } from './quickLookSize';

interface Props {
  core: CoreClient;
  root: string;
  path: string;
  /** The session's folder, as FileView takes it. */
  cwd?: string;
  machine?: string;
  /** This file's place among the files the tree shows. */
  n: number;
  total: number;
  /** `refocus`: put the focus back on the tree row (Space, Esc, the close button); a click elsewhere keeps its own focus. */
  onClose: (refocus: boolean) => void;
  onOpen: () => void;
  /** Keys that reach the dialog itself (not a control inside it) go on to the tree's key handler. */
  onKeyDown: (e: KeyboardEvent) => void;
}

const dirOf = (p: string) => p.slice(0, Math.max(0, p.lastIndexOf('/')));
const baseOf = (p: string) => p.slice(p.lastIndexOf('/') + 1);

export function QuickLook({ core, root, path, cwd, machine, n, total, onClose, onOpen, onKeyDown }: Props) {
  const t = useContext(Tr);
  const [pref, setPref] = useState<QlPref>(readPref);
  const prefRef = useRef(pref);
  prefRef.current = pref;
  const [win, setWin] = useState({ w: window.innerWidth, h: window.innerHeight });
  useEffect(() => {
    const f = () => setWin({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener('resize', f);
    return () => window.removeEventListener('resize', f);
  }, []);
  const px = sizePx(pref, win.w, win.h);

  const dialog = useRef<HTMLDivElement>(null);
  // `onClose` changes every render of the tree: the document listeners read it from here and bind once.
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    // A press outside the card closes it (the workspace behind stays usable, so nothing else would).
    const down = (e: globalThis.PointerEvent) => !dialog.current?.contains(e.target as Node) && closeRef.current(false);
    // Esc closes it wherever the focus is: WebKit gives a clicked button no focus, and an iframe keeps its keys. A key
    // something took already (the Find bar's Esc) is not ours.
    const esc = (e: globalThis.KeyboardEvent) => e.key === 'Escape' && !e.defaultPrevented && !e.isComposing && (e.preventDefault(), closeRef.current(true));
    document.addEventListener('pointerdown', down, true);
    document.addEventListener('keydown', esc);
    return () => (document.removeEventListener('pointerdown', down, true), document.removeEventListener('keydown', esc));
  }, []);

  // A quote sends the words to the composer, which the card covers.
  useEffect(() => {
    const done = () => closeRef.current(false);
    window.addEventListener(QUOTED_EVENT, done);
    return () => window.removeEventListener(QUOTED_EVENT, done);
  }, []);

  const save = (next: QlPref) => (setPref(next), writePref(next));
  const choose = (k: Preset) => !pref.locked && save({ ...PRESETS[k], locked: pref.locked });
  const active = presetOf(pref);

  function up() {
    if (!drag.current) return;
    drag.current = null;
    writePref(prefRef.current);
  }
  const drag = useRef<{ edge: Edge; pointerId: number; x: number; y: number; w: number; h: number } | null>(null);
  const down = (edge: Edge) => (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || pref.locked) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { edge, pointerId: e.pointerId, x: e.clientX, y: e.clientY, w: px.w, h: px.h };
  };
  // The card stays centred, so a side grows by twice the pointer's move: the edge under the pointer follows it.
  const move = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    // The button came up where nothing saw it, or another pointer moves: the drag is over.
    if ((e.buttons & 1) === 0 || e.pointerId !== d.pointerId) return up();
    if (win.w <= 0 || win.h <= 0) return;
    const g = grow(d.edge);
    const p = prefRef.current;
    // Set the ref first: a release before the next render must still write this size.
    const next = {
      ...p,
      w: g.x ? ratioOf(clampPx((d.w + 2 * g.x * (e.clientX - d.x)) / win.w, win.w, MIN_W), win.w) : p.w,
      h: g.y ? ratioOf(clampPx((d.h + 2 * g.y * (e.clientY - d.y)) / win.h, win.h, MIN_H), win.h) : p.h,
    };
    prefRef.current = next;
    setPref(next);
  };

  const outside = outsideRoot(path);
  const name = baseOf(path);
  return createPortal(
    <div className="qlwrap">
      <div
        ref={dialog}
        className="ql"
        role="dialog"
        aria-modal="true"
        aria-label={t('files.quickLook.label', { name })}
        tabIndex={-1}
        data-path={path}
        data-locked={pref.locked || undefined}
        style={{ width: px.w, height: px.h }}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return;
          if (e.key === 'Escape') {
            if (e.defaultPrevented) return; // the Find bar took this one; the next Esc is ours
            e.preventDefault();
            e.stopPropagation();
            onClose(true);
          } else if (e.target === e.currentTarget) onKeyDown(e);
        }}
      >
        {/* A click on a button here must not take the focus from the tree row: Space, arrows and Enter go on working. */}
        <div className="qh" onMouseDown={(e) => (e.target as HTMLElement).closest('button') && e.preventDefault()}>
          <b title={path}>{name}</b>
          <span className="dirp">{dirOf(path)}</span>
          <div className="fv-seg" role="group" aria-label={t('files.quickLook.size')}>
            {(['default', 'large'] as const).map((k) => (
              <button key={k} type="button" aria-pressed={active === k} disabled={pref.locked} title={pref.locked ? t('files.quickLook.locked') : undefined} onClick={() => choose(k)}>
                {t(k === 'default' ? 'files.quickLook.default' : 'files.quickLook.large')}
              </button>
            ))}
          </div>
          <button
            type="button"
            className="qlock"
            aria-pressed={pref.locked}
            aria-label={t(pref.locked ? 'files.quickLook.unlock' : 'files.quickLook.lock')}
            title={t(pref.locked ? 'files.quickLook.unlock' : 'files.quickLook.lock')}
            onClick={() => save({ ...pref, locked: !pref.locked })}
          >
            <svg width="12" height="12" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
              {pref.locked ? (
                <path
                  fill="currentColor"
                  d="M4 4v2h-.25A1.75 1.75 0 0 0 2 7.75v5.5c0 .966.784 1.75 1.75 1.75h8.5A1.75 1.75 0 0 0 14 13.25v-5.5A1.75 1.75 0 0 0 12.25 6H12V4a4 4 0 1 0-8 0Zm6.5 2h-5V4a2.5 2.5 0 0 1 5 0Zm-6.75 1.5h8.5a.25.25 0 0 1 .25.25v5.5a.25.25 0 0 1-.25.25h-8.5a.25.25 0 0 1-.25-.25v-5.5a.25.25 0 0 1 .25-.25Z"
                />
              ) : (
                <g fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round">
                  <rect x="2.75" y="7" width="10.5" height="7" rx="1.5" />
                  <path d="M5 7V4.5a3 3 0 0 1 5.8-1" />
                </g>
              )}
            </svg>
          </button>
          <button type="button" className="btn p" disabled={outside} onClick={onOpen}>
            {t('files.quickLook.open')} <kbd className="kbd">⏎</kbd>
          </button>
          <button type="button" className="qx" aria-label={t('files.quickLook.close')} title={t('files.quickLook.close')} onClick={() => onClose(true)}>
            <Icon name="x" size={12} />
          </button>
        </div>
        <div className="qb">
          {outside ? (
            <div className="qlout" role="status">
              <b>{t('files.quickLook.outsideTitle')}</b>
              <p>{t('files.quickLook.outsideBody', { path })}</p>
            </div>
          ) : (
            <FileView key={`${root}\0${path}`} core={core} file={{ root, path }} cwd={cwd} machine={machine} visible readOnly />
          )}
        </div>
        <div className="qf">
          <span>
            <kbd className="kbd">↑</kbd>
            <kbd className="kbd">↓</kbd> {t('files.quickLook.hintNext')}
          </span>
          <span>
            <kbd className="kbd">Space</kbd> / <kbd className="kbd">Esc</kbd> {t('files.quickLook.hintClose')}
          </span>
          <span>
            <kbd className="kbd">⏎</kbd> {t('files.quickLook.hintOpen')}
          </span>
          <span className="sp" />
          <span>{t('files.quickLook.position', { n, total })}</span>
        </div>
        {!pref.locked &&
          EDGES.map((edge) => <div key={edge} className="qrz" data-edge={edge} aria-hidden="true" onPointerDown={down(edge)} onPointerMove={move} onPointerUp={up} onPointerCancel={up} onLostPointerCapture={up} />)}
      </div>
    </div>,
    document.body,
  );
}
