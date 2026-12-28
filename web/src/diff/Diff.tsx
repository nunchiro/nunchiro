// Diff (±) widget (spec B3 Diff, ticket v1b-11): the focused session's changes against the commit that was HEAD
// when it started, plus untracked files. Read only. Other widgets open it at a path with `openDiff(path)`.
// Ticket 222 (B19a): a "Latest turn / Changes" scope; Latest turn lists only the files the last finished turn wrote.
// Ticket 374: the list keeps itself current (window focus, a finished turn, every 30 s), an old turn row opens with
// only its files, a Branch scope compares with where the branch left origin's default branch, and an SSH session's
// diff goes over the owner's Remote path. Refresh shape from artifacts-widget/Artifacts.tsx useChanges; behaviour
// reference t3code apps/web/src/components/DiffPanel.tsx:500-504 and :678-700 (MIT).
// Ticket 373: one header button (gitAction.ts) commits, pushes or opens a PR, only when pressed: by the app's own form
// or strip, or by asking the session's agent.
import { Icon } from '../icons/Icon';
import { FileIcon } from '../files/FileIcon';
import { baseName } from '../files/open';
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { waitForBoot, type CoreClient } from '../api';
import { chatFeed, type ChatEvent } from '../chat/feed';
import { mergeEvents } from '../chat/model';
import type { Key, T } from '../i18n';
import { COLOURS, HIDE_LIST } from '../features/diff-options';
import { useFeatureSetting } from '../settings/useFeatureSetting';
import type { Session } from '../types';
import { changeSignature, partitionFiles } from './fullFile';
import { agentLive, appAction, ASK_AGENT, gitAction, keepWay, ladder, promptKey, storedWay, type GitFacts, type Way } from './gitAction';
import { createdText, PrForm } from './PrForm';
import { CommitForm, committedText } from './CommitForm';
import { prChipChanged } from '../chat/PrChip';
import { PrView } from '../pr/PrView';
import { PushStrip, pushedText, WayMenu } from './GitPush';
import { agentName } from '../chat/conversation';
import { finishedTurnAt, keepScope, latestTurn, latestTurnPartial, scoped, storedScope, type Scope } from './scope';
import { listState, truncatedNote } from './state';
import { ErrorDetails, lineError, rawError } from '../errors';
import { askNew } from '../NewSession';
import { useFreeNotes } from '../chat/contextRefs';
import { NoteItem, NotesBar } from './NoteCards';
import { Stack } from './Stack';
import './diff.css';

// Mirrors crates/nunchiro-core/src/diff/mod.rs (serde shapes).
export type Base = { kind: 'commit'; sha: string } | { kind: 'no_commits' } | { kind: 'not_git' };
export type Change = {
  path: string;
  status: string;
  old_path: string | null;
  additions: number | null;
  deletions: number | null;
  binary: boolean;
  /** The file's stat as a number; changes with each write. Absent from an older core. */
  stamp?: number | null;
};
/** Ticket 374: whether the Branch scope can compare; `default` is a remote branch name such as `origin/main`. */
export type Branch = { kind: 'ready'; default: string } | { kind: 'no_origin' } | { kind: 'on_default' };
export type DiffList = { type: 'diff'; base: Base | null; base_missing?: boolean; files: Change[]; truncated: boolean; branch?: Branch; git?: GitFacts };
export type Patch = { type: 'diff_file'; path: string; status: string; old_path: string | null; binary: boolean; too_large: boolean; patch: string | null };

/** `diff.open <path>`: the window opens Diff for the focused session, at `path` when given, in `scope` when given
 *  (ticket 222; kept first, so a Diff that mounts on this event opens in it). */
export const DIFF_OPEN = 'nunchiro:diff.open';
export function openDiff(path?: string, scope?: Scope, files?: string[]) {
  if (scope) keepScope(scope);
  // Ticket 374: `files` (a turn row's own) narrow the turn scope to that turn instead of the latest one.
  window.dispatchEvent(new CustomEvent(DIFF_OPEN, { detail: { path, scope, files } }));
}

/** Ticket 374: a diff request for a session on another machine goes over the owner's Remote path (server.rs). */
export function diffRequest(machine: string | undefined, request: { op: string; [k: string]: unknown }) {
  return machine ? { op: 'remote', machine, request } : request;
}
/** The list or one file of the Diff, as every reader of this folder asks for it. */
export const askDiff = <R,>(core: CoreClient, machine: string | undefined, op: 'diff_list' | 'diff_file', session: string, branch: boolean, more: object = {}) =>
  core.request(diffRequest(machine, { op, session, ...(branch ? { scope: 'branch' } : {}), ...more })) as Promise<R>;
/** Ticket 373: how long after a press a refresh tick keeps the button waiting when the agent has not shown working. */
const SENT_WAIT_MS = 5_000;
/** Re-read so the list and the status bar count agree mid-turn (chrome/SessionFacts.tsx reads as often). */
export const REFRESH_MS = 30_000;
/** Width at which the Diff panel places a collapsible left file tree beside the code (never above). */
const LAYOUT_SPLIT_AT = 660;

const SCOPES: Scope[] = ['turn', 'changes', 'branch'];
const SCOPE_KEYS = { turn: 'diff.scope.turn', changes: 'diff.scope.changes', branch: 'diff.scope.branch' } as const;
const STATUS = new Set(['M', 'A', 'D', 'R', 'C', 'T', 'U', '?']);
/** A git status letter in the window's language (ticket 492); an unknown letter shows as itself. */
const statusWord = (t: T, s: string) => (STATUS.has(s) ? t(`mw.diff.st.${s}` as Key) : s);
export const ext = (p: string) => (/\.([^./]+)$/.exec(p)?.[1] ?? '').slice(0, 4).toLowerCase() || '·';
export const counts = (c: Change) => (c.binary ? 'binary' : c.additions === null ? '' : `+${c.additions} −${c.deletions ?? 0}`);
export { listState, truncatedNote } from './state';

/** The files of the session's last finished turn, from its chat events; null before one finished (or for a session
 *  without a transcript). shortcut: reads the newest chat page and live pages only, so a finished turn more than 200
 *  events back is not seen; page back with `older` if long turns make the scope show disabled after a finished turn. */
function useLatestTurn(session: string | null): { files: string[] | null; at: number | null; partial?: boolean } {
  const [got, setGot] = useState<{ session: string | null; files: string[] | null; at: number | null; partial?: boolean }>({ session: null, files: null, at: null });
  useEffect(() => {
    if (!session) return;
    let live = true;
    let stop: (() => void) | undefined;
    let events: ChatEvent[] = [];
    let generation: number | null = null;
    void waitForBoot().then((boot) => {
      if (!live) return;
      stop = chatFeed(boot).open(session, {
        page: (p, kind) => {
          if (p.schema_version !== 1) return;
          events = kind === 'reset' || p.generation !== generation ? p.events : mergeEvents(events, p.events);
          generation = p.generation;
          setGot({ session, files: latestTurn(events), at: finishedTurnAt(events), partial: latestTurnPartial(events) });
        },
        error: () => {},
      });
    });
    return () => {
      live = false;
      stop?.();
    };
  }, [session]);
  return got.session === session ? got : { files: null, at: null, partial: false };
}

/** Ticket 373: the number of the session's open PR the app knows of (its agent's own `gh` calls, from the transcript),
 *  else null. shortcut: a PR opened outside the app, or merged since, is not seen; the ladder then offers a PR and the
 *  agent finds it. */
const OPEN_PR = new Set(['draft', 'open', 'checks_pass', 'checks_fail', 'approved']);
function useOpenPr(session: string | null, tick: number): number | null {
  const [got, setGot] = useState<{ session: string | null; open: number | null }>({ session: null, open: null });
  useEffect(() => {
    if (!session) return;
    let live = true;
    void waitForBoot()
      .then((boot) => chatFeed(boot).prChip(session))
      .then((c) => live && setGot({ session, open: c && OPEN_PR.has(c.state) ? Number(/\/pull\/(\d+)$/.exec(c.url)?.[1] ?? 0) : null }), () => {});
    return () => {
      live = false;
    };
  }, [session, tick]);
  return got.session === session ? got.open : null;
}

/** Beside the right icon bar (±) with `onClose`; inside a layout zone (07b gallery widget) without it. `t` is the
 *  window's catalogue: no Tr provider sits above a layout zone, so the context alone read English (ticket 222). */
/** Ticket 374: `machine` is an SSH session's machine; `browser` is a paired browser, which may not use Remote. */
export function DiffDock({ core, session, label, owner, focus, onClose, t, machine, browser }: { core: CoreClient; session: string | null; label: string; owner?: Session | null; focus: { path?: string; files?: string[]; n: number }; onClose?: () => void; t: T; machine?: string; browser?: boolean }) {
  // The list and the patch are kept with what they were read for: a refresh shows the old one until the new arrives.
  const [got, setGot] = useState<{ session: string | null; ask: 'session' | 'branch'; list: DiffList | null; error: string }>({ session: null, ask: 'session', list: null, error: '' });
  const [selected, setSelected] = useState<string | null>(null);
  const [jump, setJump] = useState(0); // ticket 374: a choice in the list (or openDiff) scrolls the stack to that file
  const picked = useRef<string | null>(null); // the file a person chose; what the panel chose itself may change under it
  const choose = (path: string) => {
    picked.current = path;
    setSelected(path);
    setJump((n) => n + 1);
  };
  const [force, setForce] = useState(0); // the refresh button re-reads the patches too (diff/Stack.tsx)
  const fresh = useRef(true); // ticket 463: Diff opened or Refresh pressed: the core reads git now, not its kept list
  const [pinned, setPinned] = useState<{ session: string | null; files: string[] } | null>(null); // an old turn row's files
  const [reached, setReached] = useState<string | null>(null); // the file the arrow keys last reached: the list's one tab stop
  const [tick, setTick] = useState(0);
  const [scope, setScope] = useState<Scope>(storedScope);
  const [filesMode, setFilesMode] = useState<'all' | 'one'>('all');
  const [contentMode, setContentMode] = useState<'diff' | 'full'>('diff');
  const [viewed, setViewed] = useState<Map<string, string>>(() => new Map());
  const [treeUser, setTreeUser] = useState(true);
  const [wideLayout, setWideLayout] = useState(false);
  const [popOpen, setPopOpen] = useState(false);
  const [localOpen, setLocalOpen] = useState(false);
  const asideRef = useRef<HTMLElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  const pickBtnRef = useRef<HTMLButtonElement>(null);
  const latest = useLatestTurn(session);
  const turn = pinned && pinned.session === session ? pinned.files : latest.files;
  // shortcut: an old turn row passes only its files, so its own `files_partial` is not seen; pass it through openDiff if needed.
  const partial = !(pinned && pinned.session === session) && !!latest.partial;
  const remoteOff = !!machine && !!browser; // web access refuses Remote (http/browser.rs), so a plain state
  // Ticket 261: the view options (Settings > Appearance > Diff); the stack reads its own (diff/Stack.tsx).
  const [hideList] = useFeatureSetting(HIDE_LIST);
  const [colours] = useFeatureSetting(COLOURS);
  const ask = scope === 'branch' ? 'branch' : 'session';
  const mine = got.session === session;
  const now = mine && got.ask === ask ? got : null; // the list read for this session and scope
  const list = now?.list ?? null;
  const error = now?.error ?? '';
  const branch = mine ? got.list?.branch : undefined; // any list of this session says whether Branch can compare
  // Latest turn needs a finished turn and Branch a branch to compare; until then the list stays on Changes.
  const shown: Scope = scope === 'turn' && turn ? 'turn' : scope === 'branch' && branch?.kind === 'ready' ? 'branch' : 'changes';
  const off = (s: Scope) => (s === 'turn' ? !turn : s === 'branch' ? branch?.kind !== 'ready' : false);
  const offTip = (s: Scope) => (s === 'turn' ? t('diff.scope.noTurn') : t(branch?.kind === 'on_default' ? 'diff.branch.onDefault' : 'diff.branch.noOrigin'));
  const pick = (s: Scope) => {
    setScope(s);
    keepScope(s);
    setPinned(null);
  };
  // Ticket 373: after a press the button waits ('' = sent) until the turn ends, which re-reads the list, or a refresh;
  // a send that failed keeps its reason here. One press can never queue a second request behind the first.
  const prNumber = useOpenPr(session, tick);
  const openPr = prNumber !== null;
  const [sent, setSent] = useState<string | null>(null);
  // The app's Push: the strip is open for this session; `pushed` is the foot line after one.
  const [way, setWay] = useState<Way>(storedWay);
  // The strip keeps the git facts of the press: a list re-read (scope, refresh, an error) never re-arms it.
  const [strip, setStrip] = useState<{ session: string; git: GitFacts } | null>(null);
  const [pushed, setPushed] = useState<{ session: string; text: string; url?: string } | null>(null);
  const [form, setForm] = useState<string | null>(null);
  const [viewing, setViewing] = useState<string | null>(null); // the PR view opened from the form or its foot line
  useEffect(() => (setStrip(null), setForm(null)), [session]);
  const working = !!owner?.attention.working;
  const wasWorking = useRef(working);
  // A refresh tick (focus, 30 s, a finished turn) may come before the agent shows working: it ends the wait only once
  // the working flag was seen or SENT_WAIT_MS passed.
  const wait = useRef({ at: 0, seen: false });
  useEffect(() => {
    if (working && sent === '') wait.current.seen = true;
    if (wasWorking.current && !working && sent === '') setTick((n) => n + 1);
    wasWorking.current = working;
  }, [working, sent]);
  useEffect(() => setSent(null), [session]);
  useEffect(() => {
    const w = wait.current;
    setSent((s) => (s !== '' || w.seen || Date.now() - w.at > SENT_WAIT_MS ? null : s));
  }, [tick]);
  // Only a local session: the facts are read for it alone (a few git calls per list). A terminal session can push
  // through the app.
  const wantGit = !!owner && !machine;

  useEffect(() => {
    picked.current = focus.path ?? null;
    setPinned(null);
    setViewed(new Map());
    setPopOpen(false);
    setLocalOpen(false);
  }, [session]);
  useEffect(() => {
    const el = asideRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(([entry]) => {
      const next = entry.contentRect.width >= LAYOUT_SPLIT_AT;
      setWideLayout((prev) => {
        if (prev !== next) setPopOpen(false);
        return next;
      });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useEffect(() => {
    if (!popOpen) return;
    const onDown = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (popRef.current?.contains(target) || pickBtnRef.current?.contains(target)) return;
      setPopOpen(false);
    };
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        setPopOpen(false);
        pickBtnRef.current?.focus();
      }
    };
    document.addEventListener('pointerdown', onDown, true);
    window.addEventListener('keydown', onKey, true);
    return () => {
      document.removeEventListener('pointerdown', onDown, true);
      window.removeEventListener('keydown', onKey, true);
    };
  }, [popOpen]);
  useEffect(() => {
    picked.current = focus.path ?? null;
    setSelected(focus.path ?? null);
    setJump((n) => n + 1);
    setPinned(focus.files ? { session, files: focus.files } : null);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- a turn row's files belong to the session focused when it was clicked
  }, [focus]);
  // Window focus and every 30 s re-read the list, so edits made outside the app show without Refresh.
  useEffect(() => {
    const on = () => setTick((n) => n + 1);
    window.addEventListener('focus', on);
    const timer = setInterval(on, REFRESH_MS);
    return () => {
      window.removeEventListener('focus', on);
      clearInterval(timer);
    };
  }, []);
  // `openDiff(path, scope)` (the chat's per-turn row): switch scope and re-read the list, which the turn just changed.
  useEffect(() => {
    const on = (e: Event) => {
      const s = (e as CustomEvent<{ scope?: Scope }>).detail?.scope;
      if (s !== 'turn' && s !== 'changes' && s !== 'branch') return;
      setScope(s);
      setTick((n) => n + 1);
    };
    window.addEventListener(DIFF_OPEN, on);
    return () => window.removeEventListener(DIFF_OPEN, on);
  }, []);
  // A finished turn is keyed by its event, not the files array, which is new on every chat page.
  useEffect(() => {
    if (!session || remoteOff) return;
    let live = true;
    const asked = fresh.current ? { fresh: true } : {};
    fresh.current = false;
    askDiff<DiffList>(core, machine, 'diff_list', session, ask === 'branch', { ...(wantGit ? { git: true } : {}), ...asked })
      .then((next) => {
        if (!live) return;
        setGot({ session, ask, list: next, error: '' });
        // A refresh keeps the file being read; the first list opens at the asked path, else the first tracked file.
        // An untracked file nobody picked (all there was to show) gives way to the first tracked change.
        const parts = partitionFiles(next.files);
        const firstPrimary = parts.primary[0]?.path ?? null;
        setSelected((path) => (path !== picked.current && parts.local.some((f) => f.path === path) ? firstPrimary : next.files.some((f) => f.path === path) ? path : focus.path ?? firstPrimary));
      })
      .catch((e: Error) => live && setGot({ session, ask, list: null, error: rawError(e) }));
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- focus.path is read once per list, never a reason to re-read
  }, [core, session, machine, remoteOff, ask, tick, latest.at, wantGit]);
  const files = useMemo(() => (list && shown === 'turn' && turn ? scoped(list.files, turn) : list?.files ?? []), [list, shown, turn]);
  // In Turn files scope, every file belongs to the turn (including newly created files); collapse untracked noise only in broader scopes.
  const { primary, local } = useMemo(() => (shown === 'turn' ? { primary: files, local: [] } : partitionFiles(files)), [files, shown]);
  // The file shown in the view: the selected one while the scope lists it.
  const current = selected && files.some((f) => f.path === selected) ? selected : primary[0]?.path ?? files[0]?.path ?? null;
  const selectedLocal = !!(current && local.some((f) => f.path === current));
  const stackFiles = useMemo(
    () => (selectedLocal ? local.filter((f) => f.path === current) : primary),
    [selectedLocal, local, current, primary],
  );
  const fileByPath = useMemo(() => new Map((list?.files ?? []).map((f) => [f.path, f])), [list]);
  // A viewed mark stays valid only while the file's diff signature matches what was reviewed.
  const viewedPaths = useMemo(() => {
    const active = new Set<string>();
    for (const [p, sig] of viewed) {
      const f = fileByPath.get(p);
      if (f && changeSignature(f) === sig) active.add(p);
    }
    return active;
  }, [viewed, fileByPath]);
  useEffect(() => {
    if (!list) return;
    setViewed((prev) => {
      let dirty = false;
      for (const [p, sig] of prev) {
        const f = fileByPath.get(p);
        if (!f || changeSignature(f) !== sig) {
          dirty = true;
          break;
        }
      }
      if (!dirty) return prev;
      const next = new Map<string, string>();
      for (const [p, sig] of prev) {
        const f = fileByPath.get(p);
        if (f && changeSignature(f) === sig) next.set(p, sig);
      }
      return next;
    });
  }, [list, fileByPath]);
  const toggleViewed = (path: string, next?: boolean) =>
    setViewed((prev) => {
      const f = fileByPath.get(path);
      const sig = f ? changeSignature(f) : null;
      const currently = sig !== null && prev.get(path) === sig;
      const want = next !== undefined ? next : !currently;
      const copy = new Map(prev);
      if (want && sig !== null) copy.set(path, sig);
      else copy.delete(path);
      return copy;
    });
  const viewedCount = useMemo(() => primary.filter((f) => viewedPaths.has(f.path)).length, [primary, viewedPaths]);
  const activeFile = files.find((f) => f.path === current) ?? primary[0] ?? null;
  const primaryIdx = current ? primary.findIndex((f) => f.path === current) : -1;
  const stepFile = (delta: number) => {
    if (!primary.length) return;
    const baseIdx = primaryIdx < 0 ? 0 : primaryIdx;
    const nextIdx = Math.max(0, Math.min(primary.length - 1, baseIdx + delta));
    choose(primary[nextIdx].path);
  };
  const base = list?.base;
  // An SSH session (`machine`) has no button: its prompt would go to this Mac's core, which does not have it.
  const ours = !machine && owner && owner.id === session && list && base?.kind !== 'not_git' ? owner : null;
  const agentAct = ours ? gitAction(ours, list?.git ?? null, openPr) : null;
  // An ask the app runs itself (Push): by the app unless the last pick was the agent and there is one to ask.
  const appAct = ours ? appAction(list?.git ?? null, openPr) : null;
  const live = !!ours && agentLive(ours);
  const byApp = !!appAct && (way === 'app' || !live);
  const agent = ours ? agentName(ours.kind, ours.acp_agent) : '';
  // The agent path's label follows the rung, also while the app path is off (the default branch).
  const rung = appAct && list?.git ? ladder(list.git, openPr).ask : null;
  const askLabel = rung ? ASK_AGENT[rung] : undefined;
  const act = byApp ? appAct : askLabel && agentAct ? { ...agentAct, label: askLabel } : agentAct;
  const gitTip = byApp
    ? act?.why && t(act.why, { branch: list?.git?.branch ?? '' })
    : sent
      ? t('gitActions.sendFailed', { error: lineError(t, sent) })
      : sent === ''
        ? t('gitActions.why.working')
        : act?.why
          ? t(act.why, { branch: list?.git?.branch ?? '' })
          : undefined;
  const gitAsk = byApp ? act?.ask ?? null : sent === '' ? null : act?.ask ?? null;
  // The list may be stale (a branch switched since): the facts are read again at the press, and a changed state
  // sends nothing and shows its own label and reason.
  const press = async () => {
    if (!gitAsk || !session || !owner) return;
    if (byApp) return gitAsk === 'push' ? (list?.git ? setStrip({ session, git: list.git }) : undefined) : setForm(session);
    setSent('');
    wait.current = { at: Date.now(), seen: false };
    try {
      const fresh = await askDiff<DiffList>(core, machine, 'diff_list', session, ask === 'branch', { git: true, fresh: true });
      if (gitAction(owner, fresh.git ?? null, openPr).ask !== gitAsk) {
        setGot({ session, ask, list: fresh, error: '' });
        setSent(null);
        return;
      }
      await core.request({ op: 'agent_prompt', id: session, text: t(promptKey(gitAsk)) });
    } catch (e) {
      setSent(rawError(e) || 'refused');
    }
  };
  // The base sits where the language puts it ("vs abc1234", "abc1234 기준"); the sha keeps its mono span.
  const vs = t('diff.head.vs', { base: '\u0000' }).split('\u0000');
  const state = remoteOff
    ? t('diff.ssh.unavailable')
    : shown === 'branch' && list && !files.length
      ? t('diff.branch.empty')
      : listState(session, list, error, t) ?? (files.length ? null : t(partial ? 'diff.scope.turnUnknown' : 'diff.scope.turnEmpty'));
  // Real-app 11-10 defect 3: a turn that ran commands and lists no file may still have changed some; Changes is one press
  // away. A list with files adds nothing (coordinator, round 2: nearly every real turn runs a command).
  const showAll = shown === 'turn' && partial && !files.length && !!list?.files.length && (
    // The button leaves with the press: focus goes to the Changes radio it chose, not to the page.
    <button type="button" className="btn" onClick={(e) => (e.currentTarget.closest('aside')?.querySelector<HTMLElement>('[data-scope="changes"]')?.focus(), pick('changes'))}>
      {t('diff.scope.showChanges')}
    </button>
  );
  const stacked = !!(session && list && !state);
  const notes = useFreeNotes(remoteOff ? null : session);
  // Their file is no longer in the Diff, so no patch shows them.
  const gone = list && !list.truncated && !list.base_missing ? notes.filter((n) => n.branch === (ask === 'branch') && !list.files.some((f) => f.path === n.path)) : [];
  const treeShown = wideLayout && treeUser && !hideList && stacked;
  const listedFiles = useMemo(() => (localOpen ? [...primary, ...local] : primary), [primary, local, localOpen]);
  // needs 172: the list is one tab stop (the file reached, else the selected one, else the first) and Up, Down, Home and End
  // move through it, as the Files tree does (files/FilesTree.tsx); Enter or Space on a file opens its diff, as any button.
  const stop = [reached, current].find((p) => p && listedFiles.some((f) => f.path === p)) ?? listedFiles[0]?.path;
  const onListKey = (e: KeyboardEvent<HTMLUListElement>) => {
    const paths = listedFiles.map((f) => f.path);
    const at = paths.indexOf((e.target as HTMLElement).closest<HTMLElement>('[data-path]')?.dataset.path ?? '');
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: paths.length - 1 }[e.key];
    if (at < 0 || to === undefined || e.nativeEvent.isComposing) return;
    e.preventDefault();
    e.currentTarget.querySelectorAll<HTMLElement>('[data-path]')[Math.max(0, Math.min(paths.length - 1, to))]?.focus();
  };
  // needs 172: a radio group is one tab stop; the arrows move to the other scope and choose it (a disabled one is skipped).
  const onScopeKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key) || e.nativeEvent.isComposing) return;
    e.preventDefault();
    const on = SCOPES.filter((s) => !off(s));
    const next = on[(on.indexOf(shown) + (e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 1) + on.length) % on.length];
    if (!next || next === shown) return;
    pick(next);
    e.currentTarget.querySelector<HTMLElement>(`[data-scope="${next}"]`)?.focus();
  };
  const renderFileRow = (f: Change) => {
    const isViewed = viewedPaths.has(f.path);
    return (
      <li key={f.path}>
        <button
          type="button"
          className={isViewed ? 'it viewed' : 'it'}
          aria-pressed={current === f.path}
          data-path={f.path}
          tabIndex={f.path === stop ? 0 : -1}
          onClick={() => (choose(f.path), setPopOpen(false))}
        >
          <FileIcon name={f.path} />
          <span className="dname">
            <span className="mono" data-tip={f.path} data-tip-clip="">
              {f.path}
            </span>
            <span className="m">
              <span className="dst" data-s={f.status} title={statusWord(t, f.status)}>
                {statusWord(t, f.status)}
              </span>
              {f.old_path && <> · {t('mw.diff.from', { path: f.old_path })}</>} {counts(f) && <> · {counts(f)}</>}
            </span>
          </span>
        </button>
      </li>
    );
  };
  const renderFileList = () => (
    <ul className="dfiles" aria-label={t('mw.diff.changedFiles')} onKeyDown={onListKey} onFocus={(e) => setReached((e.target as HTMLElement).dataset.path ?? null)}>
      {primary.map(renderFileRow)}
      {local.length > 0 && (
        <li className="dlocal-head">
          <button type="button" className="dlocal-fold" data-local-toggle="" aria-expanded={localOpen} onClick={() => setLocalOpen((o) => !o)}>
            <Icon name={localOpen ? 'chevron-down' : 'chevron-right'} size={12} />
            <span>{t('diffview.untracked')}</span>
            <span className="dlocal-n">{local.length}</span>
          </button>
        </li>
      )}
      {localOpen && local.map(renderFileRow)}
    </ul>
  );
  const pickerControls =
    !hideList && stacked ? (
      <span className="dpick-wrap">
        {!treeShown && (
          <button
            type="button"
            ref={pickBtnRef}
            className="dpick"
            aria-haspopup="listbox"
            aria-expanded={popOpen}
            aria-label={activeFile ? t('diffview.pickFile', { name: baseName(activeFile.path) }) : t('diffview.chooseFile')}
            onClick={() => setPopOpen((o) => !o)}
          >
            {activeFile && <FileIcon name={activeFile.path} />}
            <span className="dpick-nm">{activeFile ? baseName(activeFile.path) : t('diffview.noFiles')}</span>
            {activeFile && counts(activeFile) && <span className="dpick-st">{counts(activeFile)}</span>}
            {activeFile && (
              <span className="dpick-pos">
                {selectedLocal ? t('diffview.local') : `${Math.max(1, primaryIdx + 1)}/${primary.length}`}
              </span>
            )}
            <Icon name="chevron-down" size={12} />
          </button>
        )}
        <button type="button" className="dbtn" aria-label={t('diffview.prevFile')} data-tip={t('diffview.prevFile')} disabled={primaryIdx <= 0} onClick={() => stepFile(-1)}>
          ‹
        </button>
        <button type="button" className="dbtn" aria-label={t('diffview.nextFile')} data-tip={t('diffview.nextFile')} disabled={primaryIdx < 0 || primaryIdx >= primary.length - 1} onClick={() => stepFile(1)}>
          ›
        </button>
      </span>
    ) : undefined;
  const localNotice = selectedLocal ? (
    <div className="dnote" role="note">
      {t('diffview.untrackedNotice')}{' '}
      {primary[0] && (
        <button type="button" className="dlink" onClick={() => choose(primary[0].path)}>
          {t('diffview.backToTracked')}
        </button>
      )}
    </div>
  ) : list?.truncated ? (
    <div className="dnote" role="note">
      {truncatedNote(list.files.length, t)}
    </div>
  ) : undefined;

  return (
    <aside ref={asideRef} className={`${onClose ? 'dock r' : 'dock zone'} diff${stacked ? ' wide' : ''}`} aria-label={t('mw.diff.title')} data-colours={colours} data-wide={wideLayout ? '' : undefined}>
      <div className="ph">
        <span className="grip" aria-hidden>
          ⋮⋮
        </span>
        <span className="pt">
          <Icon name="diff" size={14} /> <span className="pt-t">{t('mw.diff.title')}</span>
        </span>
        {base && base.kind !== 'not_git' && !list?.base_missing && (
          <span className="dbase" title={base.kind === 'commit' ? base.sha : undefined}>
            {vs[0]}
            {base.kind === 'commit' ? <span className="mono">{base.sha.slice(0, 7)}</span> : t('diff.head.emptyRepo')}
            {vs[1]} · {shown === 'branch' && branch?.kind === 'ready' ? t('diff.branch.base', { branch: branch.default }) : t(shown === 'turn' ? 'diff.scope.turnBase' : 'diff.head.checkoutStart')} · {t(files.length === 1 ? 'diff.head.files.one' : 'diff.head.files.other', { n: files.length })}
          </span>
        )}
        <span className="r">{session ? (machine ? `${label} · ${machine}` : label) : ''}</span>
        {/* Ticket 373: aria-disabled keeps the reason reachable by focus (the app tooltip shows for the focused element). */}
        {act && (
          <button type="button" className="btn dgit" aria-disabled={gitAsk ? undefined : 'true'} data-tip={gitTip || t(act.label, { agent })} data-tip-clip={gitTip ? undefined : ''} onClick={() => void press()}>
            {t(act.label, { agent })}
          </button>
        )}
        {appAct && live && (
          <WayMenu
            way={way}
            appLabel={t(appAct.label)}
            agentLabel={t(askLabel ?? 'gitActions.label.askPush', { agent })}
            agentWhy={agentAct?.ask ? undefined : agentAct?.why ?? 'gitActions.why.notRunning'}
            onPick={(w) => (setWay(w), keepWay(w), setStrip(null), setForm(null))}
            t={t}
          />
        )}
        <button
          className="dbtn"
          aria-label={t('mw.diff.refresh')}
          title={t('mw.diff.refreshTip')}
          onClick={() => {
            fresh.current = true;
            setTick((t) => t + 1);
            setForce((n) => n + 1);
            setSent(null); // ticket 373: the person's own Refresh ends the wait after a press; automatic ticks do not
          }}
          disabled={!session || remoteOff}
        >
          ↻
        </button>
        {onClose && (
          <button className="dbtn" aria-label={t('mw.diff.closeDiff')} data-tip={t('mw.close')} onClick={onClose}>
            ×
          </button>
        )}
      </div>
      {session && strip?.session === session && (
        <PushStrip
          core={core}
          session={session}
          git={strip.git}
          pr={prNumber}
          onCancel={() => setStrip(null)}
          onPushed={(r) => {
            setStrip(null);
            setPushed({ session, text: pushedText(t, r) });
            fresh.current = true;
            setTick((n) => n + 1);
          }}
          t={t}
        />
      )}
      {session && form === session && byApp && appAct?.ask === 'commit' && (
        <CommitForm
          core={core}
          session={session}
          writer={owner?.kind === 'claude' ? agent : undefined}
          writerOff={owner?.kind === 'codex'}
          onCancel={() => setForm(null)}
          onCommitted={(c) => {
            setForm(null);
            setPushed({ session, text: committedText(t, c) });
            fresh.current = true;
            setTick((n) => n + 1);
          }}
          t={t}
        />
      )}
      {session && form === session && byApp && (appAct?.ask === 'push_pr' || appAct?.ask === 'create_pr') && (
        <PrForm
          core={core}
          session={session}
          writer={owner?.kind === 'claude' ? agent : undefined}
          writerOff={owner?.kind === 'codex'}
          onCancel={() => setForm(null)}
          onOpen={setViewing}
          onCreated={(c) => {
            setForm(null);
            setPushed({ session, text: createdText(t, c), url: c.url });
            prChipChanged(session);
            fresh.current = true;
            setTick((n) => n + 1);
          }}
          t={t}
        />
      )}
      {viewing && <PrView url={viewing} from={owner ? { id: owner.id, shell: owner.kind === 'shell' } : undefined} t={t} onClose={() => setViewing(null)} />}
      {session && !remoteOff && (
        <div className="dstrip">
          {wideLayout && !hideList && stacked && (
            <button
              type="button"
              className="dbtn"
              aria-label={t('diffview.toggleTree')}
              aria-pressed={treeShown}
              data-tip={t(treeShown ? 'diffview.hideTree' : 'diffview.showTree')}
              onClick={() => setTreeUser((v) => !v)}
            >
              <Icon name="list-unordered" size={12} />
            </button>
          )}
          <div className="dscope" role="radiogroup" aria-label={t('diff.scope.label')} onKeyDown={onScopeKey}>
            {SCOPES.map((s) => {
              const no = off(s);
              return (
                <button key={s} type="button" role="radio" data-scope={s} aria-checked={shown === s} aria-disabled={no ? 'true' : undefined} title={no ? offTip(s) : undefined} tabIndex={shown === s ? 0 : -1} onClick={() => !no && pick(s)}>
                  {t(SCOPE_KEYS[s])}
                </button>
              );
            })}
          </div>
          {stacked && (
            <>
              <span className="seg" role="group" aria-label={t('diffview.filesMode')}>
                <button type="button" aria-pressed={filesMode === 'all'} onClick={() => setFilesMode('all')}>
                  {t('diffview.allFiles')}
                </button>
                <button type="button" aria-pressed={filesMode === 'one'} onClick={() => setFilesMode('one')}>
                  {t('diffview.oneFile')}
                </button>
              </span>
              <span className="seg" role="group" aria-label={t('diffview.contentMode')}>
                <button type="button" aria-pressed={contentMode === 'diff'} onClick={() => setContentMode('diff')}>
                  {t('diffview.modeDiff')}
                </button>
                <button type="button" aria-pressed={contentMode === 'full'} onClick={() => setContentMode('full')}>
                  {t('diffview.modeFull')}
                </button>
              </span>
              <span className="dvcnt" data-viewed-count="">
                {local.length > 0
                  ? t('diffview.viewedCountWithUntracked', { viewed: viewedCount, total: primary.length, untracked: local.length })
                  : t('diffview.viewedCount', { viewed: viewedCount, total: primary.length })}
              </span>
            </>
          )}
        </div>
      )}
      {session && gone.length > 0 && (
        <div className="dgone">
          {gone.map((n) => (
            <NoteItem key={n.id} session={session} note={n} top="changed" file t={t} />
          ))}
        </div>
      )}
      {state ? (
        <div className="empty dstate" role="status">
          <span>
            {state} {showAll}
            {!session && (
              <button type="button" className="btn" onClick={() => askNew()}>
                {t('empty.startSession')}
              </button>
            )}
          </span>
          <ErrorDetails t={t} details={error} />
        </div>
      ) : (
        <div className="dmain" data-tree={treeShown ? '' : undefined}>
          {treeShown && (
            <nav className="dtree" aria-label={t('mw.diff.changedFiles')}>
              {renderFileList()}
            </nav>
          )}
          {popOpen && !treeShown && !hideList && (
            <div ref={popRef} className="dpop">
              {renderFileList()}
            </div>
          )}
          {stacked && (
            <Stack
              key={`${session}\u0000${shown === 'branch'}`}
              core={core}
              session={session!}
              machine={machine}
              branch={shown === 'branch'}
              force={force}
              files={stackFiles}
              at={current}
              jump={jump}
              t={t}
              notable={!!owner && owner.kind !== 'shell'}
              viewScope={filesMode}
              contentMode={contentMode}
              viewed={viewedPaths}
              onToggleViewed={toggleViewed}
              selector={pickerControls}
              notice={localNotice}
              onActiveChange={(p) => setSelected((cur) => (cur === p ? cur : p))}
            />
          )}
        </div>
      )}
      {session && <NotesBar key={`notes-${session}`} core={core} session={session} machine={machine} notes={notes} t={t} />}
      {pushed?.session === session && (
        <div className="dpushed" role="status">
          <span className="dpushed-t">{pushed.text}</span>
          {pushed.url && (
            <button type="button" className="btn q sm" onClick={() => setViewing(pushed.url!)}>
              {t('gitActions.pr.open')}
            </button>
          )}
          <button type="button" className="dbtn" aria-label={t('gitActions.push.dismiss')} onClick={() => setPushed(null)}>
            ×
          </button>
        </div>
      )}
    </aside>
  );
}

