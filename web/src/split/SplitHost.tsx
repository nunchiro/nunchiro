// SPLITS: the session view with its splits around it (frame-ko-e `.tsplit` / `#tmp`): left splits, then a column of the
// splits above, the view itself and the splits below, then right splits. A split's header has its icon, name, the
// Temporary chip, 📌 (widgets only) and ✕, each icon-only with a label and tooltip (NODUP). OD28-01e: the Inspector
// follows the split pane in focus (reported here), and while no Inspector is drawn a split's header has ⓘ to show it.
import { useEffect, useState, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import { SideChat } from '../chat/SideChat';
import { baseName } from '../files/open';
import { WIDGET_LABEL } from '../layout/bars';
import { Icon } from '../layout/icons';
import { resizing } from '../layout/resizing';
import { kindOf } from '../layout/model';
import { sessionName } from '../Sidebar';
import { openInspector } from '../inspector/open';
import { focusSplit, useInspectorShown, useSplitFocus } from '../inspector/useAuto';
import type { Session } from '../types';
import { Chooser, type Choice } from './Chooser';
import { BROWSER, CHOOSER, PTY, SIDE_START, RATIO, closeCenterPreview, ratioOf, selectCenterPreview, sessionOf, setRatio, useCenterPreviews, useRatios, useSplits, type CenterPreview, type Split } from './store';
import './split.css';

const PREVIEW_SPLIT_ID = 'center-preview';

interface Props {
  t: T;
  session: Session | null;
  all: Session[];
  children: ReactNode;
  widget: (item: string) => ReactNode;
  browser: (s: Session) => ReactNode;
  term: (id: string) => ReactNode;
  chat: (s: Session) => ReactNode;
  /** The window's composer bound to a split's agent session (its own send path, unchanged). */
  composer: (s: Session) => ReactNode;
  /** Reusable center Preview tab opened from Files (max 3 columns). */
  fileView: (file: { root: string; path: string }, visible: boolean, jump?: { line: number; at: number }) => ReactNode;
  core: CoreClient;
  onPick: (split: Split, c: Choice) => void;
  onPin: (split: Split) => void;
  onClose: (split: Split) => void;
}

/** A split above or below gives way to the lowest height of the main chat (split.css); one at the side keeps its share. */
const shrinks = (s: Split) => (s.side === 'up' || s.side === 'down' ? 1 : 0);

/** The gutter between a split and the chat: drag, arrows (2 %, Shift 10 %), Home/End, double-click resets. The value is the split's share. */
function Gutter({ split, t }: { split: Split; t: T }) {
  useRatios();
  const row = split.side === 'left' || split.side === 'right';
  // Moving the gutter toward the chat grows the split: left split grows to the right, a right split to the left.
  const grow = split.side === 'left' || split.side === 'up' ? 1 : -1;
  const v = ratioOf(split.id);
  const axis = (el: HTMLElement) => {
    const box = el.closest(row ? '[data-split-host]' : '.scol')?.getBoundingClientRect();
    return box ? (row ? box.width : box.height) : 0;
  };
  return (
    <div
      className="sgutter"
      data-split-gutter={split.id}
      data-axis={row ? 'x' : 'y'}
      role="separator"
      tabIndex={0}
      aria-orientation={row ? 'vertical' : 'horizontal'}
      aria-label={t('rest.st.resize')}
      aria-valuenow={v}
      aria-valuemin={RATIO.min}
      aria-valuemax={RATIO.max}
      onDoubleClick={() => setRatio(split.id, RATIO.dflt)}
      onPointerDown={(e) => {
        e.preventDefault();
        const d = { start: row ? e.clientX : e.clientY, from: v, size: axis(e.currentTarget) };
        resizing(e.currentTarget, e.pointerId, (ev) => d.size > 0 && setRatio(split.id, d.from + (grow * ((row ? ev.clientX : ev.clientY) - d.start) * 100) / d.size));
      }}
      onKeyDown={(e) => {
        const step = e.shiftKey ? 10 : 2;
        const dir = row ? { ArrowLeft: -1, ArrowRight: 1 }[e.key] : { ArrowUp: -1, ArrowDown: 1 }[e.key];
        if (e.key === 'Home') setRatio(split.id, RATIO.min);
        else if (e.key === 'End') setRatio(split.id, RATIO.max);
        else if (dir !== undefined) setRatio(split.id, v + grow * dir * step);
        else return;
        e.preventDefault();
      }}
    />
  );
}

export function SplitHost(p: Props) {
  const all = useSplits();
  const previews = useCenterPreviews();
  useRatios();
  const [maxId, setMaxId] = useState<string | null>(null);
  const inspShown = useInspectorShown();
  const aim = useSplitFocus();
  // A press or focus in a split with a session of its own aims the Inspector at it; anywhere else in the view, back at
  // the session in view. Outside the view (a sidebar, the Inspector itself) the aim stays.
  useEffect(() => {
    const at = (e: Event) => {
      const el = e.target instanceof Element ? e.target : null;
      if (el?.closest('[data-split-host]')) focusSplit(el.closest<HTMLElement>('[data-split-session]')?.dataset.splitSession ?? null);
    };
    document.addEventListener('focusin', at);
    document.addEventListener('pointerdown', at, true);
    return () => (document.removeEventListener('focusin', at), document.removeEventListener('pointerdown', at, true), focusSplit(null));
  }, []);
  useEffect(() => focusSplit(null), [p.session?.id]);
  const mine = p.session ? (all[p.session.id] ?? []) : [];
  // A closed split takes the aim with it. Its session can outlive it, so target() alone would keep showing it, and the
  // focus closeSplit gives the composer says nothing when the composer's zone is outside this view.
  const aimGone = !!aim && !mine.some((s) => sessionOf(s.what) === aim);
  useEffect(() => {
    if (aimGone) focusSplit(null);
  }, [aimGone]);
  const preview: CenterPreview | null = p.session ? (previews[p.session.id] ?? null) : null;
  // When a horizontal split is already open, attach the reusable file Preview as a tab beside it instead of adding a 4th column.
  const hostSplit = preview ? (mine.find((s) => s.side === 'right') ?? mine.find((s) => s.side === 'left') ?? null) : null;
  const standalonePreview = preview && !hostSplit ? ({ id: PREVIEW_SPLIT_ID, side: 'right' as const, what: 'preview' } satisfies Split) : null;
  // A closed split, or another session's, is not maximised any more (the id is never reused).
  const maxed = mine.find((s) => s.id === maxId) ?? (standalonePreview && maxId === PREVIEW_SPLIT_ID ? standalonePreview : null);
  const on = (side: Split['side']) =>
    mine
      .filter((s) => s.side === side)
      .flatMap((s) => (s.side === 'left' || s.side === 'up' ? [pane(s, hostSplit?.id === s.id ? preview : null), <Gutter key={`g${s.id}`} split={s} t={p.t} />] : [<Gutter key={`g${s.id}`} split={s} t={p.t} />, pane(s, hostSplit?.id === s.id ? preview : null)]));

  function previewPane(sp: Split, pv: CenterPreview) {
    const fileLabel = baseName(pv.path);
    const jump = pv.line ? { line: pv.line, at: pv.at } : undefined;
    return (
      <section
        key={sp.id}
        className="split"
        data-split-id={sp.id}
        data-center-preview=""
        data-side={sp.side}
        data-maxed={maxed?.id === sp.id ? '' : undefined}
        style={maxed ? undefined : { flex: `0 ${shrinks(sp)} ${ratioOf(sp.id)}%` }}
        tabIndex={-1}
        aria-label={p.t('rest.st.splitLabel', { name: fileLabel })}
        onKeyDown={(e) => e.key === 'Escape' && maxed?.id === sp.id && !e.defaultPrevented && (setMaxId(null), e.stopPropagation())}
      >
        <div className="sph sph-tabs" onDoubleClick={(e) => !(e.target as HTMLElement).closest('button') && setMaxId(maxed?.id === sp.id ? null : sp.id)}>
          <div className="sp-tablist" role="tablist" aria-label={p.t('rest.widgets.preview.title')}>
            <span className="sp-tabw">
              <button type="button" className="sp-tab" role="tab" aria-selected="true" data-preview-tab="">
                <Icon kind="files" size={14} />
                <span className="sp-tl" data-tip-clip="" data-tip={pv.path}>{fileLabel}</span>
              </button>
              <button
                type="button"
                className="lx sp-tabx"
                data-close-preview-tab=""
                aria-label={p.t('rest.widgets.preview.closeAria')}
                data-tip={p.t('rest.widgets.preview.closeAria')}
                onClick={() => p.session && closeCenterPreview(p.session.id)}
              >
                ✕
              </button>
            </span>
          </div>
          <span className="sp" />
          <button type="button" className="lx" aria-label={p.t(maxed?.id === sp.id ? 'rest.st.restore' : 'rest.st.maximise')} aria-pressed={maxed?.id === sp.id} data-tip={p.t(maxed?.id === sp.id ? 'rest.st.restore' : 'rest.st.maximise')} onClick={() => setMaxId(maxed?.id === sp.id ? null : sp.id)}>
            {maxed?.id === sp.id ? '❐' : '⛶'}
          </button>
        </div>
        <div className="spb">{p.fileView({ root: pv.root, path: pv.path }, true, jump)}</div>
      </section>
    );
  }

  function pane(s: Split, attached: CenterPreview | null) {
    const sid = sessionOf(s.what);
    const started = sid ? p.all.find((x) => x.id === sid) : undefined;
    const kind = kindOf(s.what);
    const pty = s.what === PTY;
    const firstPty = mine.find((x) => x.what === PTY)?.id === s.id;
    const browser = s.what === BROWSER;
    const firstBrowser = mine.find((x) => x.what === BROWSER)?.id === s.id;
    const name =
      s.what === SIDE_START
        ? p.t('chat.side.title')
        : s.what === CHOOSER
          ? p.t('rest.st.newSplit')
          : s.what === PTY
            ? `Agent terminal (PTY)${p.session ? ` · ${sessionName(p.session)}` : ''}`
            : started
              ? sessionName(started)
              : sid
                ? p.t('rest.st.ended')
                : `${WIDGET_LABEL(s.what)}${p.session ? ` · ${sessionName(p.session)}` : ''}`;
    const icon = s.what === SIDE_START ? 'agents' : s.what === CHOOSER ? 'layout' : s.what === PTY ? 'terminal' : started ? (started.kind === 'shell' ? 'terminal' : 'agents') : sid ? '' : kind;
    const body =
      s.what === SIDE_START ? <><SideChat id={s.id} t={p.t} /><div className="empty">{p.t('chat.side.starting')}</div></> : s.what === CHOOSER ? (
        <Chooser t={p.t} core={p.core} onPick={(c) => p.onPick(s, c)} onClose={() => p.onClose(s)} />
      ) : sid ? (
        started?.state === 'running' ? (started.kind === 'shell' ? (
          p.term(started.id)
        ) : (
          <div className="schat">
            <div className="schatv">{p.chat(started)}</div>
            {p.composer(started)}
          </div>
        )) : <div className="empty">{started ? p.t('rest.st.isState', { name, state: started.state }) : p.t('rest.st.gone')}</div>
      ) : pty && p.session ? (
        firstPty ? p.term(p.session.id) : <div className="empty">{p.t('sidePane.termInSplit')}</div>
      ) : browser && p.session ? (
        firstBrowser ? p.browser(p.session) : <div className="empty">This session’s browser is in a split</div>
      ) : (
        p.widget(s.what)
      );
    const pvActive = !!attached?.active;
    const pvFile = attached ? baseName(attached.path) : '';
    const canPin = !sid && s.what !== CHOOSER && s.what !== SIDE_START && !browser && !pty && !pvActive;
    const inspFor = s.what === CHOOSER || s.what === SIDE_START ? null : (started ?? (sid ? null : p.session));
    return (
      <section
        key={s.id}
        className="split"
        data-split-id={s.id}
        data-split-session={started?.id}
        data-side={s.side}
        data-maxed={maxed?.id === s.id ? '' : undefined}
        style={maxed ? undefined : { flex: `0 ${shrinks(s)} ${ratioOf(s.id)}%` }}
        tabIndex={-1}
        aria-label={p.t('rest.st.splitLabel', { name })}
        onKeyDown={(e) => e.key === 'Escape' && maxed?.id === s.id && !e.defaultPrevented && (setMaxId(null), e.stopPropagation())}
      >
        <div className={`sph${attached ? ' sph-tabs' : ''}`} onDoubleClick={(e) => !(e.target as HTMLElement).closest('button') && setMaxId(maxed?.id === s.id ? null : s.id)}>
          {attached ? (
            <div className="sp-tablist" role="tablist" aria-label={p.t('rest.st.splitLabel', { name })}>
              <button
                type="button"
                className="sp-tab"
                role="tab"
                aria-selected={!pvActive}
                onClick={() => p.session && selectCenterPreview(p.session.id, false)}
              >
                <Icon kind={icon} size={14} />
                <span className="sp-tl" data-tip-clip="" data-tip={name}>{name}</span>
              </button>
              <span className="sp-tabw">
                <button
                  type="button"
                  className="sp-tab"
                  role="tab"
                  aria-selected={pvActive}
                  data-preview-tab=""
                  onClick={() => p.session && selectCenterPreview(p.session.id, true)}
                >
                  <Icon kind="files" size={14} />
                  <span className="sp-tl" data-tip-clip="" data-tip={attached.path}>{pvFile}</span>
                </button>
                <button
                  type="button"
                  className="lx sp-tabx"
                  data-close-preview-tab=""
                  aria-label={p.t('rest.widgets.preview.closeAria')}
                  data-tip={p.t('rest.widgets.preview.closeAria')}
                  onClick={() => p.session && closeCenterPreview(p.session.id)}
                >
                  ✕
                </button>
              </span>
            </div>
          ) : (
            <>
              <Icon kind={icon} size={14} />
              <b data-tip-clip="" data-tip={name}>{name}</b>
              <span className="chipt" data-tip={p.t('rest.st.temporaryTip')}>{p.t('rest.st.temporary')}</span>
            </>
          )}
          <span className="sp" />
          {!inspShown && inspFor && (
            <button type="button" className="lx" data-split-inspector="" aria-label={p.t('inspector.splitOpen', { name: sessionName(inspFor) })} data-tip={p.t('inspector.splitOpen', { name: sessionName(inspFor) })} onClick={() => (focusSplit(started?.id ?? null), openInspector())}>
              ⓘ
            </button>
          )}
          {/* Pseudo splits (browser, agent PTY, terminal) and sessions are not layout widget kinds: nothing to pin. */}
          {canPin && (
            <button type="button" className="lx" aria-label={p.t('rest.st.keep')} data-tip={p.t('rest.st.keepTip')} onClick={() => p.onPin(s)}>
              📌
            </button>
          )}
          <button type="button" className="lx" aria-label={p.t(maxed?.id === s.id ? 'rest.st.restore' : 'rest.st.maximise')} aria-pressed={maxed?.id === s.id} data-tip={p.t(maxed?.id === s.id ? 'rest.st.restore' : 'rest.st.maximise')} onClick={() => setMaxId(maxed?.id === s.id ? null : s.id)}>
            {maxed?.id === s.id ? '❐' : '⛶'}
          </button>
          <button type="button" className="lx" aria-label={p.t('rest.st.closeSplit')} data-tip={p.t('rest.st.closeSplit')} onClick={() => p.onClose(s)}>
            ✕
          </button>
        </div>
        <div className="spb">
          {attached ? (
            <>
              <div className="sp-panel" hidden={pvActive}>{body}</div>
              {p.fileView({ root: attached.root, path: attached.path }, pvActive, attached.line ? { line: attached.line, at: attached.at } : undefined)}
            </>
          ) : (
            body
          )}
        </div>
      </section>
    );
  }

  return (
    <div className="shost" data-split-host data-session={p.session?.id} data-maxed={maxed ? maxed.side : undefined}>
      {on('left')}
      <div className="scol">
        {on('up')}
        {p.children}
        {on('down')}
      </div>
      {on('right')}
      {standalonePreview && preview && (
        <>
          <Gutter key={`g${PREVIEW_SPLIT_ID}`} split={standalonePreview} t={p.t} />
          {previewPane(standalonePreview, preview)}
        </>
      )}
    </div>
  );
}
