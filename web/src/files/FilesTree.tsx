// Files sidebar (▤): the focused session's folder or worktree as an ARIA tree. Folders load lazily through
// `files_list`; rows are virtualised, so a folder with 10,000 entries lists without freezing. Refreshes wait
// while the pointer or focus is inside, and so does a switch of the focused session: rows never move under the pointer
// (the projects tree's rule).
import { useVirtualizer } from '@tanstack/react-virtual';
import { useCallback, useContext, useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import './files.css';
import { buildDirGitMarks, isGone, listDir, searchFileNames, type DirListing, type Entry } from './api';
import { ensureSprite, folderTier, iconFor, iconTone } from './icons';
import { FOLDER_STYLE } from './folderStyle';
import { outsideRoot } from '../artifacts/host';
import { openFileAt, type FileRef } from './open';
import { Icon } from '../icons/Icon';
import { atPath } from '../images/nativeDrop';
import { PLAIN } from '../plainText';
import { Tr } from '../i18n';
import { ErrorDetails, plainError, tipError, rawError } from '../errors';
import { askNew } from '../NewSession';
import { QuickLook } from './QuickLook';
import { useFeatureSetting } from '../settings/useFeatureSetting';

const REFRESH_MS = 5000;
const SEARCH_WAIT_MS = 100;
const SEARCH_CAP = 200;

interface Row {
  path: string;
  entry: Entry;
  depth: number;
}
type Listing = DirListing;

/** Highlights the first case-insensitive substring match of `q` inside `name`. */
function matchName(name: string, q: string): ReactNode {
  if (!q) return name;
  const i = name.toLowerCase().indexOf(q.toLowerCase());
  if (i < 0) return name;
  return (
    <>
      {name.slice(0, i)}
      <mark>{name.slice(i, i + q.length)}</mark>
      {name.slice(i + q.length)}
    </>
  );
}

/** Builds a filtered tree of rows matching `q`, combining loaded directory listings with core `files_search` hits. */
function filteredRows(map: Map<string, Listing>, remoteHits: string[], q: string): Row[] {
  const ql = q.toLowerCase();
  type Node = { name: string; path: string; entry: Entry; kids: Map<string, Node> };
  const root: Node = { name: '', path: '', entry: { name: '', kind: 'dir', size: 0, ignored: false, git: null }, kids: new Map() };
  const entryMeta = new Map<string, Entry>();
  const recordLoaded = (dir: string) => {
    const l = map.get(dir);
    if (!l || 'error' in l) return;
    for (const e of l) {
      const p = join(dir, e.name);
      entryMeta.set(p, e);
      if (e.kind === 'dir') recordLoaded(p);
    }
  };
  recordLoaded('');

  const addPath = (fullPath: string, isDir: boolean) => {
    const parts = fullPath.split('/').filter(Boolean);
    let cur = root;
    parts.forEach((part, idx) => {
      const p = parts.slice(0, idx + 1).join('/');
      const leafDir = idx < parts.length - 1 || isDir;
      let kid = cur.kids.get(part);
      if (!kid) {
        const meta = entryMeta.get(p);
        const entry: Entry = meta ?? { name: part, kind: leafDir ? 'dir' : 'file', size: 0, ignored: false, git: null };
        kid = { name: part, path: p, entry, kids: new Map() };
        cur.kids.set(part, kid);
      }
      cur = kid;
    });
  };

  for (const [p, e] of entryMeta) {
    if (p.toLowerCase().includes(ql)) addPath(p, e.kind === 'dir');
  }
  for (const p of remoteHits) addPath(p, false);

  const out: Row[] = [];
  const flatten = (n: Node, depth: number) => {
    const kids = [...n.kids.values()].sort((a, b) =>
      (b.entry.kind === 'dir' ? 1 : 0) - (a.entry.kind === 'dir' ? 1 : 0) || a.name.localeCompare(b.name),
    );
    for (const k of kids) {
      out.push({ path: k.path, entry: k.entry, depth });
      if (k.entry.kind === 'dir') flatten(k, depth + 1);
    }
  };
  flatten(root, 0);
  return out;
}

interface Props {
  core: CoreClient;
  connected: boolean;
  /** The focused session: its id is the core's root. */
  session: Shown;
  /** Open folders per session id (window settings). */
  expanded: Record<string, string[]>;
  onExpanded: (root: string, paths: string[]) => void;
  /** The active file tab, marked in the tree when it belongs to the session shown. */
  selected: FileRef | null;
  /** v1a-65: the dock's side button, in the header. */
  action?: ReactNode;
  /** Optional handler overriding the default file-tab open event (e.g. reusable center Preview tab). */
  onOpenFile?: (root: string, path: string) => void;
}
type Shown = { id: string; cwd: string; label: string; machine?: string } | null;

const join = (dir: string, name: string) => (dir ? `${dir}/${name}` : name);
const parentOf = (p: string) => p.slice(0, Math.max(0, p.lastIndexOf('/')));
const rowPx = () => parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--row')) || 22;

export function FilesTree({ core, connected, session: focused, expanded: allExpanded, onExpanded, selected, action, onOpenFile }: Props) {
  const inside = useRef({ pointer: false, focus: false });
  // The session whose tree is shown: it follows the focused one only while the pointer and focus are outside.
  const [held, setHeld] = useState<Shown>(focused);
  const latest = useRef(focused);
  latest.current = focused;
  useEffect(() => {
    if (!inside.current.pointer && !inside.current.focus) setHeld(focused);
  }, [focused]);
  const release = () => !inside.current.pointer && !inside.current.focus && setHeld(latest.current);
  const session = held?.id === focused?.id ? focused : held;
  const root = session?.id ?? null;
  const machine = session?.machine;
  const t = useContext(Tr);
  const expanded = useMemo(() => (root && allExpanded[root]) || [], [root, allExpanded]);
  const [dirs, setDirs] = useState<{ root: string | null; map: Map<string, Listing> }>({ root, map: new Map() });
  const map = dirs.root === root ? dirs.map : new Map<string, Listing>();
  const [active, setActive] = useState(0);
  const [query, setQuery] = useState('');
  // The path Quick Look shows, or null: it follows the file, not a row index, so a refresh that adds files cannot swap it.
  const [quickLook, setQuickLook] = useState<string | null>(null);
  const [searchHits, setSearchHits] = useState<{ root: string | null; q: string; paths: string[] }>({ root: null, q: '', paths: [] });
  const [folderStyle, setFolderStyle] = useFeatureSetting(FOLDER_STYLE);
  const scroller = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const open = useMemo(() => new Set(expanded), [expanded]);
  useEffect(ensureSprite, []);
  const q = query.trim();

  useEffect(() => {
    if (!root || !q || !connected) return;
    let live = true;
    const timer = setTimeout(() => {
      searchFileNames(core, root, q, machine)
        .then((m) => {
          if (!live) return;
          const paths = (m.matches ?? []).map((x) => x.path).slice(0, SEARCH_CAP);
          setSearchHits({ root, q, paths });
        })
        .catch(() => {
          if (live) setSearchHits({ root, q, paths: [] });
        });
    }, SEARCH_WAIT_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [core, root, machine, q, connected]);

  // Replies can overtake each other (the core lists outside its lock): a listing older than one already shown for
  // that folder, or for a session no longer focused, is dropped.
  const current = useRef(root);
  current.current = root;
  const seq = useRef({ next: 0, shown: new Map<string, number>() });
  // A remote listing holds one of the window's 4 shared request slots for a whole SSH round trip (http/mod.rs MAX_JOBS),
  // so a remote session's listings go one after another; `queued` counts the loads not yet done.
  const remote = useRef({ last: Promise.resolve(), queued: 0 });
  const load = useCallback(
    async (paths: string[]) => {
      if (!root) return;
      const n = ++seq.current.next;
      const one = (p: string) =>
        listDir(core, root, p, machine).then(
          (e): [string, Listing] => [p, e],
          (e): [string, Listing] => [p, { error: rawError(e) }],
        );
      let got: [string, Listing][];
      if (!machine) got = await Promise.all(paths.map(one));
      else {
        const r = remote.current;
        r.queued++;
        const run = r.last.then(async () => {
          const out: [string, Listing][] = [];
          for (const p of paths) out.push(await one(p));
          return out;
        });
        r.last = run.then(() => undefined);
        got = await run.finally(() => r.queued--);
      }
      if (current.current !== root || got.some(([, l]) => 'error' in l && /core disconnected/.test(l.error))) return;
      const shown = seq.current.shown;
      const fresh = got.filter(([p]) => (shown.get(`${root}\0${p}`) ?? -1) < n);
      for (const [p] of fresh) shown.set(`${root}\0${p}`, n);
      setDirs((d) => {
        const next = new Map(d.root === root ? d.map : []);
        for (const [p, l] of fresh) next.set(p, l);
        return { root, map: next };
      });
    },
    [core, root, machine],
  );

  // The root and every open folder, now and every few seconds unless the pointer or focus is inside.
  const all = useMemo(() => ['', ...expanded], [expanded]);
  useEffect(() => {
    if (!connected) return;
    void load(all);
    const t = setInterval(() => {
      if (machine && remote.current.queued) return; // the last remote refresh is still running
      if (!inside.current.pointer && !inside.current.focus && document.visibilityState === 'visible') void load(all);
    }, REFRESH_MS);
    return () => clearInterval(t);
  }, [load, all, connected, machine]);

  const rows = useMemo(() => {
    if (q) {
      const hits = searchHits.root === root && searchHits.q === q ? searchHits.paths : [];
      return filteredRows(map, hits, q);
    }
    const out: Row[] = [];
    const walk = (dir: string, depth: number) => {
      const l = map.get(dir);
      if (!l || 'error' in l) return;
      for (const entry of l) {
        const path = join(dir, entry.name);
        out.push({ path, entry, depth });
        if (entry.kind === 'dir' && open.has(path)) walk(path, depth + 1);
      }
    };
    walk('', 0);
    return out;
  }, [map, open, q, searchHits, root]);

  const dirGitMarks = useMemo(() => buildDirGitMarks(map), [map]);

  const v = useVirtualizer({ count: rows.length, getScrollElement: () => scroller.current, estimateSize: rowPx, overscan: 12 });
  const lookAt = quickLook ? (rows[active]?.path === quickLook ? active : rows.findIndex((x) => x.path === quickLook)) : -1;
  const at = lookAt >= 0 ? lookAt : Math.min(active, Math.max(0, rows.length - 1));
  // Quick Look ends when its file is gone from the tree, or the session shown (or focused: ⌘1..9) is another one.
  const lookRow = lookAt >= 0 ? rows[lookAt] : undefined;
  useEffect(() => void (quickLook && !lookRow && setQuickLook(null)), [quickLook, lookRow]);
  useEffect(() => setQuickLook(null), [root, focused?.id]);

  const toggle = (path: string) => {
    if (!root) return;
    if (open.has(path)) onExpanded(root, expanded.filter((p) => p !== path && !p.startsWith(`${path}/`)));
    else {
      onExpanded(root, [...expanded, path]);
      void load([path]);
    }
  };
  const activate = (r: Row) => {
    if (r.entry.kind === 'dir') {
      if (!q) toggle(r.path);
      return;
    }
    if (root) (onOpenFile ? onOpenFile(root, r.path) : openFileAt(root, r.path));
  };
  const focusRow = (i: number) => {
    setActive(i);
    v.scrollToIndex(i);
    requestAnimationFrame(() => scroller.current?.querySelector<HTMLElement>(`[data-index="${i}"]`)?.focus());
  };
  const closeQuickLook = (refocus: boolean) => {
    setQuickLook(null);
    setActive(at);
    if (refocus) focusRow(at);
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Backspace') e.preventDefault(); // see Code.tsx: never "go back" out of the window
    const r = rows[at];
    if (!r || e.nativeEvent.isComposing) return;
    const go = (i: number) => (e.preventDefault(), focusRow(Math.max(0, Math.min(rows.length - 1, i))));
    // Quick Look (Space) shows files only: Up and Down step over folders, Home and End go to the first and last file.
    const seek = (from: number, by: 1 | -1) => {
      e.preventDefault();
      for (let i = from; i >= 0 && i < rows.length; i += by)
        if (rows[i].entry.kind !== 'dir') return (setQuickLook(rows[i].path), focusRow(i));
    };
    if (quickLook && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) seek(at + (e.key === 'ArrowDown' ? 1 : -1), e.key === 'ArrowDown' ? 1 : -1);
    else if (quickLook && (e.key === 'Home' || e.key === 'End')) seek(e.key === 'Home' ? 0 : rows.length - 1, e.key === 'Home' ? 1 : -1);
    else if (quickLook && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) e.preventDefault();
    else if (e.key === ' ' && (e.ctrlKey || e.metaKey || e.altKey)) return;
    else if (e.key === ' ' && quickLook) (e.preventDefault(), closeQuickLook(true));
    else if (e.key === ' ' && r.entry.kind !== 'dir') (e.preventDefault(), setQuickLook(r.path));
    else if (e.key === 'Escape' && quickLook) (e.preventDefault(), e.stopPropagation(), closeQuickLook(true));
    else if (e.key === 'ArrowDown') go(at + 1);
    else if (e.key === 'ArrowUp') go(at - 1);
    else if (e.key === 'Home') go(0);
    else if (e.key === 'End') go(rows.length - 1);
    else if (e.key === 'ArrowRight' && r.entry.kind === 'dir') {
      e.preventDefault();
      if (!q && !open.has(r.path)) toggle(r.path);
      else if (rows[at + 1]?.depth === r.depth + 1) focusRow(at + 1);
    } else if (e.key === 'ArrowLeft') {
      e.preventDefault();
      if (!q && r.entry.kind === 'dir' && open.has(r.path)) toggle(r.path);
      else if (r.depth > 0) focusRow(rows.findIndex((x) => x.path === parentOf(r.path)));
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if (quickLook && outsideRoot(r.path)) return; // the card's "Open in tab" is off for it too
      setQuickLook(null);
      setActive(at);
      activate(r);
    }
  };

  const top = map.get('');
  const message = !session
    ? t('files.noSession')
    : top && 'error' in top
      ? isGone(top.error)
        ? t('rest.pf.tree.gone')
        : plainError(t, top.error)
      : top && !top.length
        ? t('rest.pf.tree.empty')
        : null;
  const name = session ? session.cwd.replace(/\/+$/, '').split('/').pop() || session.cwd : '';

  const nextFolderStyle = folderStyle === 'tinted' ? 'chevron' : 'tinted';
  const styleTip = t(folderStyle === 'tinted' ? 'files.folderStyle.tinted' : 'files.folderStyle.chevron');

  return (
    <aside className="files" aria-label={t('rest.pf.tree.files')} data-folders={folderStyle}>
      <div className="ph">
        <span className="pt">{t('rest.pf.tree.files')}</span>
        <span className="r" title={session?.cwd}>
          {name}
        </span>
        <button
          type="button"
          className="fstyle-btn"
          aria-label={styleTip}
          aria-pressed={folderStyle === 'tinted'}
          data-tip={styleTip}
          onClick={() => setFolderStyle(nextFolderStyle)}
        >
          <Icon name="file-directory" size={12} />
        </button>
        {action}
      </div>
      {session && !message && (
        <div className="fhead">
          <div className="fsearch">
            <Icon name="search" size={12} />
            <input
              {...PLAIN}
              ref={searchRef}
              type="text"
              placeholder={t('files.searchFiles')}
              aria-label={t('files.searchFiles')}
              value={query}
              onChange={(e) => (setQuery(e.target.value), setActive(0))}
              onKeyDown={(e) => {
                if (e.key === 'Escape' && query) {
                  e.preventDefault();
                  e.stopPropagation();
                  setQuery('');
                }
              }}
            />
            {query && (
              <button
                type="button"
                className="fclear"
                aria-label={t('files.clearSearch')}
                onClick={() => (setQuery(''), searchRef.current?.focus())}
              >
                <Icon name="x" size={12} />
              </button>
            )}
          </div>
        </div>
      )}
      {message ? (
        <div className="empty" role="status">
          {/* One child: .empty spreads its children apart, which would drop the button to the bottom. */}
          <span>
            {message}
            {session && top && 'error' in top && !isGone(top.error) && <ErrorDetails t={t} details={top.error} />}
            {!session && (
              <>
                {' '}
                <button type="button" className="btn" onClick={() => askNew()}>
                  {t('empty.startSession')}
                </button>
              </>
            )}
          </span>
        </div>
      ) : q && !rows.length ? (
        <div className="empty" role="status">
          <span>{t('files.noMatch', { query: q })}</span>
        </div>
      ) : (
        <div
          className="tree ftree"
          ref={scroller}
          role="tree"
          aria-label={t('rest.pf.tree.filesIn', { name })}
          onKeyDown={onKey}
          onPointerEnter={() => (inside.current.pointer = true)}
          onPointerLeave={() => ((inside.current.pointer = false), release())}
          onFocus={() => (inside.current.focus = true)}
          onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && ((inside.current.focus = false), release())}
        >
          <div style={{ height: v.getTotalSize(), position: 'relative' }}>
            {v.getVirtualItems().map((item) => {
              const r = rows[item.index];
              const dir = r.entry.kind === 'dir';
              const l = dir ? map.get(r.path) : undefined;
              const isOpen = q ? true : open.has(r.path);
              const tier = dir ? folderTier(r.entry.name, r.entry.ignored) : undefined;
              const sym = iconFor(r.entry.name, r.entry.kind, isOpen);
              const tone = iconTone(sym, tier);
              const folderGit = dir && !r.entry.ignored ? (r.entry.git ?? dirGitMarks.get(r.path) ?? null) : null;
              return (
                <div
                  key={r.path}
                  data-index={item.index}
                  data-path={r.path}
                  data-dir={dir ? '' : undefined}
                  data-tier={tier}
                  data-ign={r.entry.ignored ? '' : undefined}
                  className="row frow"
                  role="treeitem"
                  data-menu="files" // V2-6a
                  data-menu-arg={session ? `${session.cwd.replace(/\/+$/, '')}/${r.path}` : undefined} // ticket 375: Copy path, Reveal, Add to chat
                  aria-level={r.depth + 1}
                  aria-expanded={dir ? isOpen : undefined}
                  aria-selected={selected?.root === root && r.path === selected.path}
                  data-ignored={r.entry.ignored || undefined}
                  // Roving focus: one tab stop. Other rows use -2, not -1, so hints (Ctrl+Space f) still reach
                  // them: the hint selector skips only tabindex="-1".
                  tabIndex={item.index === at ? 0 : -2}
                  style={{ position: 'absolute', top: 0, transform: `translateY(${item.start}px)`, paddingLeft: 6 + r.depth * 12 }}
                  // v1a-65: the app tooltip; the path only when the name is cut off, a listing error always.
                  data-tip={l && 'error' in l ? tipError(t, l.error) : r.path}
                  data-tip-clip={l && 'error' in l ? undefined : ''}
                  // Ticket 371 item 22: dragged as text, so a composer's textarea takes the @path at the drop point by itself.
                  draggable={atPath(r.path) !== null}
                  onDragStart={(e) => {
                    e.dataTransfer.setData('text/plain', atPath(r.path) ?? '');
                    e.dataTransfer.effectAllowed = 'copy';
                  }}
                  onClick={() => (setActive(item.index), activate(r))}
                >
                  <span className="chev" aria-hidden>
                    {dir && (q ? <Icon name="chevron-down" size={12} /> : <Icon name={open.has(r.path) ? 'chevron-down' : 'chevron-right'} size={12} />)}
                  </span>
                  <svg className="fi" data-tone={tone} aria-hidden="true" focusable="false">
                    <use href={`#fi-${sym}`} />
                  </svg>
                  {dir && r.entry.name === '.claude' && (
                    <svg className="fi-badge" data-tone="claude" aria-hidden="true" focusable="false">
                      <use href="#fi-claude" />
                    </svg>
                  )}
                  <span className="n">{matchName(r.entry.name, q)}</span>
                  {r.entry.kind === 'symlink' && <span className="dim" aria-label={t('rest.pf.tree.link')}>↗</span>}
                  {folderGit && (
                    <span className="r fdot" data-git={folderGit} title={t('files.containsChanges')} aria-hidden="true" />
                  )}
                  {!dir && r.entry.git && (
                    <span className="r fgit" data-git={r.entry.git} aria-label={`git ${r.entry.git}`}>
                      {r.entry.git}
                    </span>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      )}
      {lookRow && root && (
        <QuickLook
          core={core}
          root={root}
          path={lookRow.path}
          cwd={session?.cwd}
          machine={machine}
          n={rows.slice(0, lookAt + 1).filter((x) => x.entry.kind !== 'dir').length}
          total={rows.filter((x) => x.entry.kind !== 'dir').length}
          onClose={closeQuickLook}
          onOpen={() => (setQuickLook(null), setActive(at), activate(lookRow))}
          onKeyDown={onKey}
        />
      )}
    </aside>
  );
}
