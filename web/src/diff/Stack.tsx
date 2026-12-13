// Ticket 374: every changed file in one scrolling view, one PatchView per file. Only the sections near the viewport
// are mounted (react-virtual), and a section asks the core for its patch when it mounts, so a 2000-file list stays
// cheap. Stacking pattern after Orca's combined PR diff viewer (pattern only; that file is Monaco-based).
import { useQuote } from '../chat/quote';
import { useVirtualizer } from '@tanstack/react-virtual';
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import { COLLAPSE, HIDE_WHITESPACE, WRAP } from '../features/diff-options';
import { readFile } from '../files/api';
import { FileIcon } from '../files/FileIcon';
import { baseName, openFileAt } from '../files/open';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { useFeatureSetting } from '../settings/useFeatureSetting';
import { counts, diffRequest, type Change, type Patch } from './Diff';
import { areAllDiffFilesCollapsed, toggleAllDiffFiles } from './diffCollapse';
import { changeSignature } from './fullFile';
import { PatchView } from './PatchView';
import './stack.css';
import { rawError } from '../errors';

const MODE_KEY = 'nunchiro.diffMode';
function storedMode(): 'unified' | 'split' {
  try {
    return localStorage.getItem(MODE_KEY) === 'split' ? 'split' : 'unified';
  } catch {
    return 'unified';
  }
}

type Got = { patch: Patch | null; error: string };
type FullGot = { status: 'ok'; text: string; lines: number } | { status: 'too_large' } | { status: 'none' };
/** A patch read waiting its turn; `live` is false once its file scrolled away or the view closed, `seen` is how many
 *  pixels of its file are on screen now. */
type Read = { live: () => boolean; seen: () => number; run: () => Promise<void> };
const HEAD = 27; // a file header's height
const LINE = 17; // a code row's height (diff.css .dl line-height)
const FULL_BASELINE_LINES = 80;
const FULL_READ_CONCURRENCY = 3;
const countLines = (text: string) => {
  let n = 1;
  for (let i = 0; i < text.length; i++) if (text.charCodeAt(i) === 10) n++;
  return n;
};
/** An open file's height before its patch is measured. */
const room = (f: Change, contentMode: 'diff' | 'full' = 'diff', full?: FullGot) => {
  if (contentMode === 'full' && f.status !== 'D' && !f.binary) {
    if (full?.status === 'ok') return HEAD + (full.lines + (f.deletions ?? 0) + 2) * LINE;
    if (!full) return HEAD + Math.max(FULL_BASELINE_LINES, (f.additions ?? 0) + (f.deletions ?? 0) + 4) * LINE;
  }
  return HEAD + ((f.additions ?? 0) + (f.deletions ?? 0) + 4) * LINE;
};

/** `at` is the file the list chose; a new `jump` scrolls to it again (a click on the file already chosen). `machine`
 *  sends the reads over Remote (an SSH session), `branch` reads the Branch scope's patches, and a new `force` (Refresh)
 *  re-reads every mounted file. */
export function Stack({
  core,
  session,
  machine,
  branch,
  force,
  files,
  at,
  jump,
  t,
  quote,
  viewScope = 'all',
  contentMode = 'diff',
  viewed,
  onToggleViewed,
  selector,
  notice,
  onActiveChange,
}: {
  core: CoreClient;
  session: string;
  machine?: string;
  branch: boolean;
  force: number;
  files: Change[];
  at: string | null;
  jump: number;
  t: T;
  quote?: (text: string) => void;
  viewScope?: 'all' | 'one';
  contentMode?: 'diff' | 'full';
  viewed: ReadonlySet<string>;
  onToggleViewed: (path: string, next?: boolean) => void;
  selector?: ReactNode;
  notice?: ReactNode;
  onActiveChange?: (path: string) => void;
}) {
  const [mode, setMode] = useState(storedMode);
  const [ws, setWs] = useFeatureSetting(HIDE_WHITESPACE);
  const [wrap, setWrap] = useFeatureSetting(WRAP);
  const [collapse, setCollapse] = useFeatureSetting(COLLAPSE);
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  // Patches by path. A re-read list keeps the old patch on screen until the new one arrives, so nothing jumps.
  const [got, setGot] = useState<Map<string, Got>>(new Map());
  // Full file text cache for Full file mode (keyed by path).
  const [fullGot, setFullGot] = useState<Map<string, FullGot>>(new Map());
  const scroller = useRef<HTMLDivElement>(null);
  const shownFiles = useMemo(() => {
    if (viewScope === 'one') {
      const picked = (at && files.find((f) => f.path === at)) || files[0];
      return picked ? [picked] : [];
    }
    return files;
  }, [viewScope, files, at]);
  // One patch read at a time: the window's requests reach the core in order, so a burst of reads (every mounted file)
  // would hold the list's own re-read behind it. A read whose file left the view is dropped before it is sent. The file
  // most on screen goes next: in mount order, the file scrolled to waited seconds behind files nobody was looking at.
  const reads = useRef<{ busy: boolean; queue: Read[] }>({ busy: false, queue: [] });
  const ask = (r: Read) => {
    const q = reads.current;
    q.queue.push(r);
    const next = () => {
      q.queue = q.queue.filter((j) => j.live()).sort((a, b) => b.seen() - a.seen());
      const job = q.queue.shift();
      if (!job) return void (q.busy = false);
      void job.run().finally(next);
    };
    if (q.busy) return;
    q.busy = true;
    queueMicrotask(next); // after the commit's other effects, so the first pick sees every file mounted with this one
  };
  // Bounded queue for Full-file reads so switching to Full file mode doesn't fire unbounded parallel RPCs.
  const fullReads = useRef<{ active: number; queue: Read[] }>({ active: 0, queue: [] });
  const askFull = (r: Read) => {
    const q = fullReads.current;
    const limit = machine ? 1 : FULL_READ_CONCURRENCY;
    q.queue.push(r);
    const pump = () => {
      q.queue = q.queue.filter((j) => j.live()).sort((a, b) => b.seen() - a.seen());
      while (q.active < limit && q.queue.length > 0) {
        const job = q.queue.shift()!;
        q.active++;
        void job.run().finally(() => {
          q.active--;
          pump();
        });
      }
    };
    queueMicrotask(pump);
  };
  const keys = shownFiles.map((f) => f.path);
  // Folded state is tracked independently of `viewed`: expanding a viewed file keeps its Viewed checkmark.
  const isShut = (path: string) => viewScope === 'all' && closed.has(path);
  // When a previously viewed file changes on disk, unfold it automatically to show the new changes.
  const prevSeen = useRef<Map<string, { sig: string; viewed: boolean }>>(new Map());
  useEffect(() => {
    const unfold: string[] = [];
    const nextMap = new Map<string, { sig: string; viewed: boolean }>();
    for (const f of files) {
      const sig = changeSignature(f);
      const prev = prevSeen.current.get(f.path);
      if (prev && prev.viewed && prev.sig !== sig) unfold.push(f.path);
      nextMap.set(f.path, { sig, viewed: viewed.has(f.path) });
    }
    prevSeen.current = nextMap;
    if (unfold.length > 0) {
      setClosed((c) => {
        if (!unfold.some((p) => c.has(p))) return c;
        const n = new Set(c);
        for (const p of unfold) n.delete(p);
        return n;
      });
    }
  }, [files, viewed]);
  // The file at the top of the view and how far into it the view starts. A re-read list that adds or drops files
  // above it (window focus, every 30 s, a finished turn) would move the text under the reader, so until the reader
  // scrolls, clicks or types, every render puts that file back at the same offset, read from the DOM: the
  // virtualizer's own correction treats a newly listed file's first measure as a resize and moves the view the wrong
  // way, and its positions lag a render behind.
  const anchor = useRef<{ key: string; offset: number } | null>(null);
  const restoring = useRef(false);
  const spyQuietUntil = useRef(0);
  const order = keys.join('\u0000');
  const listed = useRef(order);
  if (listed.current !== order) {
    listed.current = order;
    restoring.current = !!anchor.current;
  }
  const v = useVirtualizer({
    count: shownFiles.length,
    getScrollElement: () => scroller.current,
    estimateSize: (i) => (isShut(shownFiles[i].path) ? HEAD : room(shownFiles[i], contentMode, fullGot.get(shownFiles[i].path))),
    getItemKey: (i) => shownFiles[i].path,
    overscan: 3,
  });
  // Otherwise close to the library's rule: keep the view when a file above it changes size while scrolling down.
  v.shouldAdjustScrollPositionOnItemSizeChange = (item, _delta, inst) => !restoring.current && item.start < (inst.scrollOffset ?? 0) && inst.scrollDirection !== 'backward';
  const remember = (spy = false) => {
    const el = scroller.current;
    if (!el || restoring.current) return;
    const top = el.getBoundingClientRect().top;
    const sec = [...el.querySelectorAll<HTMLElement>('.dsec')].find((x) => x.getBoundingClientRect().bottom > top);
    anchor.current = sec ? { key: sec.dataset.key!, offset: top - sec.getBoundingClientRect().top } : null;
    if (spy && sec?.dataset.key && viewScope === 'all' && onActiveChange && performance.now() >= spyQuietUntil.current) {
      onActiveChange(sec.dataset.key);
    }
  };
  const release = () => {
    restoring.current = false;
  };
  useLayoutEffect(() => {
    const a = anchor.current;
    const el = scroller.current;
    // A jump's scroll event comes before the sections at the new place are in the DOM, so a render records the place too.
    if (!restoring.current) return void (el?.scrollTop && remember());
    if (!a || !el) return;
    const sec = [...el.querySelectorAll<HTMLElement>('.dsec')].find((x) => x.dataset.key === a.key);
    if (!sec) return;
    const drift = el.getBoundingClientRect().top - sec.getBoundingClientRect().top - a.offset;
    if (Math.abs(drift) < 1) return;
    el.scrollTop -= drift;
    v.scrollOffset = el.scrollTop; // the virtualizer reads its own offset before the scroll event reports it
  });
  useEffect(() => {
    if (viewScope === 'one') {
      if (scroller.current) scroller.current.scrollTop = 0;
      return;
    }
    const i = at ? shownFiles.findIndex((f) => f.path === at) : -1;
    if (i < 0) return;
    release();
    spyQuietUntil.current = performance.now() + 250;
    v.scrollToIndex(i, { align: 'start' });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- scroll on an explicit jump or mode switch only, never on scroll-spy updates
  }, [jump, viewScope]);
  const choose = (m: 'unified' | 'split') => {
    setMode(m);
    try {
      localStorage.setItem(MODE_KEY, m);
    } catch {
      // Per-viewer convenience only.
    }
  };
  const toggle = (path: string) =>
    setClosed((c) => {
      const n = new Set(c);
      if (!n.delete(path)) n.add(path);
      return n;
    });
  const handleToggleViewed = (path: string) => {
    const next = !viewed.has(path);
    onToggleViewed(path, next);
    setClosed((c) => {
      const n = new Set(c);
      if (next) n.add(path);
      else n.delete(path);
      return n;
    });
  };
  const all = areAllDiffFilesCollapsed(keys, closed);
  const anyFolded = keys.some((k) => closed.has(k));

  return (
    <section className="dview" aria-label={t('mw.diff.view')}>
      <div className="dbar">
        {selector}
        {viewScope === 'all' && (
          <span className="dfolds">
            <button
              type="button"
              className="dbtn"
              aria-label={t('diffview.collapseAll')}
              data-tip={t('diffview.collapseAll')}
              disabled={all}
              onClick={() => setClosed(toggleAllDiffFiles(keys, closed))}
            >
              <Icon name="chevron-right" size={12} />
            </button>
            <button
              type="button"
              className="dbtn"
              aria-label={t('diffview.expandAll')}
              data-tip={t('diffview.expandAll')}
              disabled={!anyFolded}
              onClick={() => setClosed(new Set())}
            >
              <Icon name="chevron-down" size={12} />
            </button>
          </span>
        )}
        {/* B21 (look 1117): short words, as the Unified / Split toggle beside them; the full name is the tooltip and the accessible name. */}
        <span className="seg" role="group" aria-label={t('diffopt.title')}>
          <button type="button" aria-label={t('field.diffHideWhitespace')} data-tip={t('field.diffHideWhitespace')} aria-pressed={ws} onClick={() => setWs(!ws)}>
            {t('diffopt.short.ws')}
          </button>
          <button type="button" aria-label={t('field.diffWrap')} data-tip={t('field.diffWrap')} aria-pressed={wrap} onClick={() => setWrap(!wrap)}>
            {t('diffopt.short.wrap')}
          </button>
          {/* Ticket 410: the same stored value as Settings > Appearance > Diff's switch (features/diff-options.tsx). */}
          <button type="button" aria-label={t('field.diffCollapse')} data-tip={t('field.diffCollapse')} aria-pressed={collapse} onClick={() => setCollapse(!collapse)}>
            {t('diffopt.short.fold')}
          </button>
        </span>
        <span className="seg" role="group" aria-label={t('mw.diff.layout')}>
          <button aria-pressed={mode === 'unified'} onClick={() => choose('unified')}>
            {t('mw.diff.unified')}
          </button>
          <button aria-pressed={mode === 'split'} onClick={() => choose('split')}>
            {t('mw.diff.split')}
          </button>
        </span>
      </div>
      {notice}
      <div className="dstack" ref={scroller} onScroll={() => remember(true)} onWheel={release} onPointerDown={release} onKeyDown={release} onTouchStart={release}>
        <div style={{ height: v.getTotalSize(), position: 'relative' }}>
          {v.getVirtualItems().map((item) => {
            const f = shownFiles[item.index];
            const shut = isShut(f.path);
            const isViewed = viewed.has(f.path);
            return (
              <div key={item.key} ref={v.measureElement} data-index={item.index} data-key={item.key} className="dsec" style={{ transform: `translateY(${item.start}px)` }}>
                <Section
                  {...{ core, session, machine, branch, force, f, mode, ws, wrap, collapse, t, quote, ask, askFull, contentMode }}
                  foldable={viewScope === 'all'}
                  shut={shut}
                  viewed={isViewed}
                  toggle={() => toggle(f.path)}
                  onToggleViewed={() => handleToggleViewed(f.path)}
                  got={got.get(f.path)}
                  put={(g) => setGot((m) => new Map(m).set(f.path, g))}
                  full={fullGot.get(f.path)}
                  putFull={(next) => setFullGot((m) => new Map(m).set(f.path, next))}
                />
              </div>
            );
          })}
        </div>
      </div>
    </section>
  );
}

function Section({
  core,
  session,
  machine,
  branch,
  force,
  f,
  foldable,
  shut,
  viewed,
  toggle,
  onToggleViewed,
  got,
  put,
  full,
  putFull,
  contentMode,
  mode,
  ws,
  wrap,
  collapse,
  t,
  quote,
  ask,
  askFull,
}: {
  ask: (r: Read) => void;
  askFull: (r: Read) => void;
  core: CoreClient;
  session: string;
  machine?: string;
  branch: boolean;
  force: number;
  f: Change;
  foldable: boolean;
  shut: boolean;
  viewed: boolean;
  toggle: () => void;
  onToggleViewed: () => void;
  got?: Got;
  put: (g: Got) => void;
  full?: FullGot;
  putFull: (next: FullGot) => void;
  contentMode: 'diff' | 'full';
  mode: 'unified' | 'split';
  ws: boolean;
  wrap: boolean;
  collapse: boolean;
  t: T;
  quote?: (text: string) => void;
}) {
  const path = f.path;
  const quoteLines = useQuote(session, path);
  // The patch is read again only when this file's entry changed (Q9 pop-J25-1: `stamp` sees a second edit with the same
  // counts) or Refresh was pressed, so the list's re-read (window
  // focus, every 30 s, a finished turn) costs no patch reads and keeps scroll, folds and an open note in place.
  const changed = changeSignature(f);
  const box = useRef<HTMLElement>(null);
  const seen = () => {
    const el = box.current?.getBoundingClientRect();
    const view = box.current?.closest('.dstack')?.getBoundingClientRect();
    return el && view ? Math.max(0, Math.min(el.bottom, view.bottom) - Math.max(el.top, view.top)) : 0;
  };
  useEffect(() => {
    if (shut) return;
    let live = true;
    ask({
      live: () => live,
      seen,
      run: () =>
        core
          .request(diffRequest(machine, { op: 'diff_file', session, path, ...(branch ? { scope: 'branch' } : {}) }))
          .then((r) => void (live && put({ patch: r as Patch, error: '' })))
          .catch((e: Error) => void (live && put({ patch: null, error: rawError(e) }))),
    });
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- put is new each render; changed and force are the re-read signals
  }, [core, session, machine, branch, path, changed, force, shut]);
  const gone = f.status === 'D';
  const name = baseName(path);
  const dir = path.length > name.length ? path.slice(0, -name.length - 1) : '';
  useEffect(() => {
    if (shut || contentMode !== 'full' || gone || f.binary) return;
    let live = true;
    askFull({
      live: () => live,
      seen,
      run: () =>
        readFile(core, session, path, machine)
          .then((r) => {
            if (!live) return;
            if (r.too_large) putFull({ status: 'too_large' });
            else if (typeof r.text === 'string') putFull({ status: 'ok', text: r.text, lines: countLines(r.text) });
            else putFull({ status: 'none' });
          })
          .catch(() => void (live && putFull({ status: 'none' }))),
    });
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- putFull and askFull are recreated each render
  }, [core, session, machine, path, changed, force, shut, contentMode, gone, f.binary]);
  return (
    // A file still loading keeps its estimated room (one screen at most): at the height of the word "Loading", more files
    // mounted and asked for their patches, and the end of the stack moved when they arrived.
    <section ref={box} aria-label={t('mw.diff.of', { path })} data-folded={shut ? '' : undefined} style={shut || got ? undefined : { minHeight: `min(${room(f, contentMode, full)}px, 100vh)` }}>
      <div className={shut ? 'fhead folded' : 'fhead'}>
        {foldable && (
          <button type="button" className="chev" aria-expanded={!shut} aria-label={t(shut ? 'diffview.expand' : 'diffview.collapse', { path })} onClick={toggle}>
            {shut ? '▸' : '▾'}
          </button>
        )}
        <FileIcon name={path} />
        <span className="dpath" data-tip={path} data-tip-clip="">
          <b className="dpath-name">{name}</b>
          {dir && (
            <span className="dpath-dir">
              <bdi>{dir}</bdi>
            </span>
          )}
        </span>
        <span className="m">{[shut && t('diffview.collapsed'), counts(f)].filter(Boolean).join(' · ')}</span>
        <button type="button" role="checkbox" className="dviewed" aria-checked={viewed} onClick={onToggleViewed}>
          <span className="dvbox" aria-hidden="true">
            {viewed && <Icon name="check" size={10} />}
          </span>
          {t('diffview.viewed')}
        </button>
        {/* needs 172: one visible control opens the file in a tab of this session; a deleted file has none. aria-disabled (not disabled) keeps the button focusable; the tooltip sits on the button itself because the app tooltip (Tooltip.tsx) shows on focus only for the focused element. */}
        <span className="dopen">
          <button type="button" className="dbtn" aria-label={t('mw.diff.openFile')} data-tip={gone ? t('mw.diff.deletedNoFile') : t('mw.diff.openFile')} aria-disabled={gone ? 'true' : undefined} onClick={() => !gone && openFileAt(session, path)}>
            ↗
          </button>
        </span>
      </div>
      {!shut && contentMode === 'full' && full?.status === 'too_large' && (
        <div className="dnote dfull-note" role="note">
          {t('diffview.fullTooLarge')}
        </div>
      )}
      {!shut && (
        <PatchView
          patch={got?.patch ?? null}
          error={got?.error ?? ''}
          mode={mode}
          ws={ws}
          wrap={wrap}
          collapse={collapse}
          t={t}
          open={gone ? undefined : (line) => openFileAt(session, path, line)}
          quote={quote}
          quoteLines={quoteLines}
          fullText={contentMode === 'full' && full?.status === 'ok' ? full.text : undefined}
        />
      )}
    </section>
  );
}
