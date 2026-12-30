// Layout: the icon bars, sidebars and folds (split out of App.tsx, needs 183).
import { roomOfTab } from '../room/room';
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type Dispatch, type ReactNode, type SetStateAction } from 'react';
import { blocked, close as paneClose, isOpen as paneOpen, PANE_MIN, PANE_SHARE, setWidth as setPaneWidth, show as paneShow, showYou, tabOf as paneTabOf, usePane, type PaneTab } from '../pane/store';
import { BrowserSpaces, handBackFromBar } from '../pane/browser/view/BrowserView';
import { SidePane, showShell } from '../pane/SidePane';
import { YOU_SPACE } from '../pane/browser/view/spaces';
import { forgetView } from '../board/views';
import type { Key, T } from '../i18n';
import { measureDom, type DragSource, type Landing } from './DragLayer';
import { BAR_W, compactOf, defaultWidth, drop as dropOnBar, freeSlot, HISTORY, icons as barIcons, maxWidth, open as openOnBar, PSEUDO, refuses, SIDEBAR_MIN, SIDEBAR_STEP, slotOf, toggleBarsAuto, where, withTree, without, WIDGET_LABEL, type Bars, type Side } from './bars';
import { IconBar, type IconInfo } from './IconBar';
import { Sidebar } from './Sidebars';
import { useArrange } from './useArrange';
import { DOCKS, useFold } from './fold';
import { apply, find, kindOf, leaves, TITLE, type Kind, type Layout, type Node, type Op } from './model';
import { renderWidget, type WindowCtx } from './windows';
import { useNest } from './nest';
import { count, LayoutStore } from './store';
import type { Decision, Session } from '../types';
import type { CoreClient } from '../api';
import { openDiff } from '../diff/Diff';
import type { OverlayKind } from '../chrome/Overlay';
import { hasBoard } from '../board/useBoardRail';
import type { Settings } from '../settings';
import { docT, startSessionOp, tipError } from '../errors';
import { leadOf, placeOf, roomOfPlace, useTeam } from '../lead/lead'; // ticket 990 (owner 11-17)
import { focusTeam, showTeamTab, useTeamAt } from '../lead/team';
import { teamWaiting } from '../tree/decisions';
import { TeamView } from '../lead/TeamView';
import { onOpenSchedules, showSchedTab, useSchedAt, useSchedulesFeed } from '../schedule/schedules'; // ticket 993
import { openBrowserTab, useBrowserTab } from '../pane/browser/view/centreTab'; // ticket 997 L1
import { SchedulesView } from '../schedule/SchedulesView';
import { onOpenHistory, showHistTab, useHistAt } from '../history/history'; // ticket 1022
import { HistoryView } from '../history/HistoryView';
import { useCard } from '../inspector/float';
import { FILES_SHOW, INSPECTOR_OPEN } from '../inspector/open';
import { useAutoInspector } from '../inspector/useAuto';

const TIP_KEY: Record<string, Key> = Object.fromEntries(['tree', 'diff', 'terminal', 'artifacts'].map((k) => [k, `shell.tip.${k}` as Key]));

type Set<T> = Dispatch<SetStateAction<T>>;
/** The views that cover a sidebar while open; with two open on one side, the later in this order stays. */
const OVERS = ['team', 'schedules', 'history'] as const;
type Over = (typeof OVERS)[number];
type FoldDeps = { layout: Layout; editing: boolean; settings: Settings; active: string | null; bars: Bars };
type Deps = {
  store: LayoutStore;
  layout: Layout;
  editing: boolean;
  bars: Bars;
  layoutSeen: boolean;
  setSettings: Set<Settings>;
  open: (id: string) => void;
  finish: () => Promise<void>;
  arrange: ReturnType<typeof useArrange>;
  runOp: (op: Op) => Promise<void>;
  paneSession: Session | null;
  paneState: ReturnType<typeof usePane>;
  showWidget: (w: string, toggleIt?: boolean) => void;
  fold: ReturnType<typeof useFold>;
  foldOf: (w: string) => string | undefined;
  toggleBoard: () => void;
  showDecisions: { current: () => void };
  t: T;
  /** v25f: Settings or the Board open in the modal over the workspace. */
  overlay: OverlayKind;
  toggleSettings: () => void;
  current: Session | null;
  nest: ReturnType<typeof useNest>;
  windowCtx: () => WindowCtx;
  /** Ticket 990 (owner 11-17): for the Team icon and view (windowCtx is not built yet while this hook runs). */
  core: CoreClient;
  sessions: Session[];
  /** Inventory N012: `sessions` as Decisions lists them (tree/decisions.ts `withoutFront`); the Team icon and view count these. */
  deciding: Session[];
  filesSession: Session | null;
  /** The project the centre shows (its tab strip), when no session is in front. */
  project?: string | null;
  owner: Decision[];
  /** The active tab: a Team tab (a room tab) names its place when no session is in front (look 1117 v4 N6). */
  active?: string | null;
  /** Widgets with something waiting inside (a pending decision): their icon gets a dot. */
  waiting: (w: string) => boolean;
  /** Bumps Search's autoFocus counter so opening Search focuses its field even while the lazy chunk loads. */
  focusSearch: () => void;
  /** Shared TerminalView builder for the side slot's Terminal body. */
  paneTerm: (id: string, on: boolean) => ReactNode;
  /** Inserts text into the active composer (for Terminal selection and Browser Annotate). */
  insert: (text: string) => void;
  /** Ref updated with whether automatic open may open the slot for Terminal/Browser without replacing another open widget. */
  canAutoOpenRef: { current: (kind: 'terminal' | 'browser', id: string) => boolean };
};

/** v1a-60: side panels fold to their icon bar while the main zone is under MAIN_MIN_COLS columns; a panel's icon and
 *  command show a folded one again. */
export function useRailFold({ layout, editing, settings, active, bars }: FoldDeps) {
  // v1a-60: side panels fold to their icon bar while the main zone is under MAIN_MIN_COLS columns (view state).
  const bodyRef = useRef<HTMLDivElement>(null);
  const fold = useFold(bodyRef, layout, editing, { size: settings.termFontSize, family: settings.termFont }, active, hasBoard);
  /** The folded node that `has` picks out, or undefined. */
  const foldedNode = (has: (n: Node) => boolean) =>
    fold.folded.find((k) => {
      const n = find(layout.root, k);
      return !!n && has(n);
    });
  const foldKey = {
    board: foldedNode(hasBoard),
    left: fold.folded.find((k) => k === DOCKS.left),
    right: fold.folded.find((k) => k === DOCKS.right),
  };
  /** The names a fold shows: a zone of several widgets gives each one (485: the status bar joins them in the window language). */
  const foldName = (k: string): string[] => {
    if (k === DOCKS.left || k === DOCKS.right) return [WIDGET_LABEL(bars.active[k === DOCKS.left ? 'left' : 'right'] ?? '')];
    const n = find(layout.root, k);
    return n ? [...new Set(leaves(n).map((z) => TITLE[kindOf(z.widgets[z.active ?? 0])]))] : [k];
  };
  // A sidebar's widget changing is the user's newest panel: it opens unfolded (before paint), whatever path opened it.
  // Only the side whose widget changed: the other side's fold stays (real-app 11-10 defect 2: Diff to Decisions unfolded the Tree).
  const openKey = `${bars.active.left}|${bars.active.right}`;
  const opened = useRef(bars.active);
  useLayoutEffect(() => {
    const was = opened.current;
    opened.current = bars.active;
    for (const sd of ['left', 'right'] as const) if (bars.active[sd] && bars.active[sd] !== was[sd] && foldKey[sd]) fold.unfold(foldKey[sd]);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [openKey]);
  /** The folded sidebar key of the bar widget that is open on its side (V1A-60), if any. */
  const foldOf = (w: string) => {
    if (kindOf(w) === 'board' && !Object.values(bars.active).includes(w)) return foldKey.board; // the board is a zone (centre tab or edge), folded like one; V2.5-38: in a sidebar, that side's fold
    const sd = where(bars, w);
    return sd && bars.active[sd] === w ? foldKey[sd] : undefined;
  };
  return { bodyRef, fold, foldKey, foldName, foldOf };
}

/** The icon bars and sidebars (LAYOUT D5b): one Tree (needs 157 (2)), a bar icon's click, the arrangement steps of the
 *  trail, the drag and the peek split, and each side's sidebar. */
export function useRails({ store, layout, editing, bars, layoutSeen, setSettings, open, finish, arrange, runOp, paneSession, paneState, showWidget, fold, foldOf, toggleBoard, showDecisions, t, overlay, toggleSettings, current, nest, windowCtx, waiting, focusSearch, core, sessions, deciding, filesSession, owner, active, project, paneTerm, insert, canAutoOpenRef }: Deps) {
  const [drag, setDrag] = useState<DragSource | null>(null);
  const [peek, setPeek] = useState<string | null>(null); // PEEKSPLIT: the bar icon dragged outside edit mode
  // Ticket 990 (owner 11-17): the Team view of the focused place's lead. Its icon is not kept in the arrangement: it joins the right
  // bar's first free slot while the place has a lead (never in Layout edit), and the view covers that side's sidebar while open.
  const teamList = useTeam(core, true);
  const teamOf = current ?? filesSession;
  // N6 (look 1117 v4): with the Team tab in front no session is current; the tab names its place (after a relaunch too).
  const tabRoom = roomOfTab(active ?? null);
  // Eighth look (Home S3): after a relaunch a view tab (Schedules) was in front and no session was current, so the bar
  // had no Team icon and Home's "Needs you" could not be reached while the lead was "resumable". With no session the
  // place is the shown project's; when that has no lead, the Home lead's view (it is about every place). The lead is
  // the teammate, running or not.
  // Look 1117 v13 (A NEW-S3-D, Home S3-3): one rule for the icon and the view: the place here when it has a lead, else
  // the Home lead's. A session's place without a lead hid the icon although Home had one.
  const shownPlace = project == null ? null : project === teamList.home ? '' : project;
  const here = (tabRoom !== null ? (tabRoom === teamList.home ? '' : tabRoom) : teamOf ? placeOf(teamOf, teamList) : null) ?? shownPlace;
  const teamPlace = here !== null && leadOf(teamList, here) ? here : leadOf(teamList, '') ? '' : null;
  const teamLead = teamPlace === null ? null : leadOf(teamList, teamPlace);
  const teamFolder = teamLead ? roomOfPlace(teamPlace!, teamList) : null;
  const [teamAt, putTeam] = useTeamAt(teamLead ? teamPlace : null);
  const teamNeeds = teamWaiting(deciding, owner, teamFolder, teamPlace === ''); // q67 look (new 2): the one shared count, for this place
  const teamSide = !!teamLead && !teamAt.tab && !!teamAt.open && !editing;
  const teamIcon = !!teamLead && !editing;
  // Ticket 993: the Schedules widget, as the Team view: its icon joins a bar's next free slot (after Team; never in Layout
  // edit), and it covers that side's sidebar while open there. One at a time on a side: the one opened last stays.
  const schedules = useSchedulesFeed(core);
  const schedFailed = !!schedules?.some((x) => x.last?.result === 'failed');
  const [schedAt, putSched] = useSchedAt();
  const [browserTab] = useBrowserTab(); // ticket 997 L1
  const schedSide = !schedAt.tab && !!schedAt.open && !editing;
  useEffect(() => onOpenSchedules(() => (schedAt.tab ? showSchedTab() : putSched({ open: true }))), [schedAt.tab, putSched]);
  // Ticket 1022: the History widget, the same way. Ticket 1073: its icon is placed on a bar (bars.ts HISTORY), not added here.
  const [histAt, putHist] = useHistAt();
  const histSide = !histAt.tab && !!histAt.open && !editing;
  useEffect(() => onOpenHistory(() => (histAt.tab ? showHistTab() : putHist({ open: true }))), [histAt.tab, putHist]);
  // The right bar's free slots take Team, then Schedules; what does not fit there joins the left bar's first free slot. Never
  // the foot slot.
  const [rightSlots, leftSlots] = (() => {
    const add = [...(teamIcon ? ['team'] : []), ...(editing ? [] : ['schedules'])];
    const fill = (l: typeof bars.right) => l.map((w, i) => (w === null && i < l.length - 1 && add.length ? add.shift()! : w));
    return [fill(bars.right), fill(bars.left)];
  })();
  /** The side each of the three opens on: the side of its icon. History always covers the right sidebar. */
  const railOf: Record<Over, Side> = { team: leftSlots.includes('team') ? 'left' : 'right', schedules: leftSlots.includes('schedules') ? 'left' : 'right', history: 'right' };
  const overOpen: Record<Over, boolean> = { team: teamSide, schedules: schedSide, history: histSide };
  const putOver = { team: putTeam, schedules: putSched, history: putHist };
  /** The view of the three that covers side `sd`, or null. */
  const overOn = (sd: Side) => OVERS.find((k) => overOpen[k] && railOf[k] === sd) ?? null;
  const closeOver = (sd: Side) => OVERS.forEach((k) => overOpen[k] && railOf[k] === sd && putOver[k]({ open: false }));
  /** A side the narrow window folded away: it is open and draws nothing. */
  const foldedAt = (sd: Side) => fold.folded.includes(DOCKS[sd]);
  const overWas = useRef(overOpen);
  useEffect(() => {
    // One of them at a time on a side: the one opened last stays (two open at load: the later in this order).
    const was = overWas.current;
    overWas.current = overOpen;
    for (const sd of ['left', 'right'] as const) {
      const on = OVERS.filter((k) => overOpen[k] && railOf[k] === sd);
      const keep = on.find((k) => !was[k]) ?? on.at(-1);
      for (const k of on) if (k !== keep) putOver[k]({ open: false });
    }
  }, [teamSide, schedSide, histSide, railOf.team, railOf.schedules]); // eslint-disable-line react-hooks/exhaustive-deps
  // needs 157 (2): the Tree is in one place, on a bar or in a zone. A tree zone wins over the bar icon (a move, never a
  // copy); a hand-edited layout.toml with more keeps the first and says so; with none anywhere it is back on the Left bar.
  const [moved1, setMoved1] = useState('');
  const zoneTrees = count(layout, 'tree');
  const treeOnBar = !!where(bars, 'tree');
  useEffect(() => {
    if (!layoutSeen) return;
    setSettings((s) => {
      const onBar = !!where(s.bars, 'tree');
      if (zoneTrees > 0 && onBar) return { ...s, bars: without(s.bars, 'tree') };
      return zoneTrees === 0 && !onBar ? { ...s, bars: withTree(s.bars) } : s;
    });
  }, [layoutSeen, zoneTrees, treeOnBar]);
  useEffect(() => {
    const extra = leaves(store.saved.root).flatMap((z) => z.widgets.flatMap((w, i) => (kindOf(w) === 'tree' ? [{ op: 'remove' as const, zone: z.id, tab: i + 1 }] : []))).slice(1);
    if (store.fileError || store.editing || !extra.length) return;
    // Pure first, then one write: a write per removal would re-run this effect mid-way. Last first, so the zones and
    // tabs named before each removal stay where they are.
    const n = extra.length;
    try {
      const one = extra.reverse().reduce((l, op) => apply(l, op), store.saved);
      store.set(one, 'one Tree').then(
        () => setMoved1(docT()('own.layout.trees', { n: n + 1, removed: n })),
        (e: Error) => setMoved1(docT()('err.layoutTrees', { n: n + 1, error: tipError(docT(), e) })),
      );
    } catch (e) {
      setMoved1(docT()('err.layoutTrees', { n: n + 1, error: tipError(docT(), e) }));
    }
  }, [store, store.saved, store.fileError, store.editing]);
  // Terminal and Browser share the single sidebar slot of their icon's bar; Preview stays pinned to the right slot.
  const termSide: Side = where(bars, 'terminal') ?? 'right';
  const browserSide: Side = where(bars, 'browser') ?? 'right';
  const sideForTab = (tab: PaneTab): Side => (tab === 'browser' ? browserSide : tab === 'preview' ? 'right' : termSide);
  const kindForTab = (tab: PaneTab): 'terminal' | 'browser' | 'preview' => (tab === 'browser' ? 'browser' : tab === 'preview' ? 'preview' : 'terminal');
  const paneTab = paneSession && paneOpen(paneState, paneSession.id) ? paneTabOf(paneState, paneSession.id) : null;
  const paneSide: Side | null = paneTab ? sideForTab(paneTab) : paneState.you && !paneSession ? browserSide : null;
  const paneKind: 'terminal' | 'browser' | 'preview' | null = paneTab ? kindForTab(paneTab) : paneState.you && !paneSession ? 'browser' : null;
  /** The pane widget hosted in side `sd` right now (when no bar widget or exclusive right view owns it), or null. */
  const paneOn = (sd: Side, b = bars): 'terminal' | 'browser' | 'preview' | null => {
    if (overOn(sd)) return null;
    if (paneState.you && !paneSession && browserSide === sd) return 'browser';
    if (b.active[sd]) return null;
    return paneSide === sd ? paneKind : null;
  };
  /** Closes any pane widget hosted on side `sd` (handing back full-size Browser first). */
  const closePaneOn = (sd: Side) => {
    if (paneSession && paneSide === sd && paneOpen(paneState, paneSession.id)) {
      if (paneState.max[paneSession.id] && paneTab === 'browser') handBackFromBar(paneSession.id);
      paneClose(paneSession.id);
    }
    if (paneState.you && browserSide === sd) showYou(false);
  };
  const clearBarSide = (sd: Side) => {
    closeOver(sd);
    setSettings((st) => (st.bars.active[sd] ? { ...st, bars: { ...st.bars, active: { ...st.bars.active, [sd]: null } } } : st));
  };
  // Automatic open is allowed only when the target side's slot is closed or already showing that same widget, or shows
  // an Inspector that opened by itself (OD28-01e: it gives the side back; inspector/auto.ts).
  canAutoOpenRef.current = (kind, id) => {
    const sd = kind === 'browser' ? browserSide : termSide;
    if (overOn(sd)) return false;
    if (bars.active[sd]) return bars.active[sd] === 'inspector' && inspAuto.canYield();
    if (paneSession && paneSession.id === id && paneOpen(paneState, id)) return kindForTab(paneTabOf(paneState, id)) === kind;
    if (paneSide === sd) return paneKind === kind;
    return true;
  };
  // Any explicit pane open (`paneShow`, `Meta+J`, `Type in terminal`, `/rewind`, file-card `Open`) claims the single slot,
  // replacing any open bar widget or exclusive right view on that side.
  const userOpenN = useRef(paneState.userOpen?.n ?? 0);
  useLayoutEffect(() => {
    const u = paneState.userOpen;
    if (!u || u.n === userOpenN.current) return;
    userOpenN.current = u.n;
    const sd = sideForTab(u.tab);
    closeOver(sd);
    if (bars.active[sd]) setSettings((st) => (st.bars.active[sd] ? { ...st, bars: { ...st.bars, active: { ...st.bars.active, [sd]: null } } } : st));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [paneState.userOpen?.n]);
  const youWas = paneState.you;
  useEffect(() => {
    if (youWas && paneSession) showYou(false);
  }, [youWas, paneSession?.id]);
  const barsOpen = `${bars.active.left}|${bars.active.right}`;
  // Another widget opened on a side closes the Team/Schedules/History view there and any pane widget on that side.
  const barsWas = useRef(barsOpen);
  useLayoutEffect(() => {
    if (barsWas.current !== barsOpen) {
      const prev = barsWas.current.split('|');
      (['left', 'right'] as const).forEach((sd, i) => {
        if (bars.active[sd] && bars.active[sd] !== prev[i]) (closeOver(sd), closePaneOn(sd));
      });
      barsWas.current = barsOpen;
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [barsOpen]);
  // One that opens takes its side from a pane, and shows on a side the narrow window had folded (as a bar widget does).
  const overs = { left: overOn('left'), right: overOn('right') };
  const oversWas = useRef(overs);
  useLayoutEffect(() => {
    const was = oversWas.current;
    oversWas.current = overs;
    for (const sd of ['left', 'right'] as const) {
      if (overs[sd]) closePaneOn(sd);
      if (overs[sd] && overs[sd] !== was[sd] && foldedAt(sd)) fold.unfold(DOCKS[sd]);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [overs.left, overs.right]);
  useEffect(() => void (paneState.you && closeOver(browserSide)), [paneState.you]); // eslint-disable-line react-hooks/exhaustive-deps
  /** The single occupant shown in side `sd`'s slot, or null. Guarantees at most one lit icon per side. */
  const shownOn = (sd: Side, b = bars): string | null =>
    overOn(sd) ?? paneOn(sd, b) ?? b.active[sd];
  // OD28-01e: the Inspector opens by itself on a wide window (inspector/auto.ts holds the rule).
  const inspSide = where(bars, 'inspector');
  const card = useCard() && !editing;
  const inspAuto = useAutoInspector({
    shown: inspSide ? shownOn(inspSide) : null,
    ready: !!inspSide && !!current && !editing,
    open: () => setSettings((st) => ({ ...st, bars: openOnBar(st.bars, 'inspector') })),
    close: () => setSettings((st) => (inspSide && st.bars.active[inspSide] === 'inspector' ? { ...st, bars: { ...st.bars, active: { ...st.bars.active, [inspSide]: null } } } : st)),
  });
  // A pane that opened by itself on the side of an Inspector the rule opened takes the side (canAutoOpenRef said yes).
  // One the user opened (`userOpen`) is another widget opened by hand: the Inspector stays closed after it.
  const userSeen = useRef(paneState.userOpen?.n ?? 0);
  useLayoutEffect(() => {
    const byUser = (paneState.userOpen?.n ?? 0) !== userSeen.current;
    userSeen.current = paneState.userOpen?.n ?? 0;
    if (byUser || !paneSide || bars.active[paneSide] !== 'inspector' || !inspAuto.canYield()) return;
    inspAuto.yieldNow();
    setSettings((st) => (st.bars.active[paneSide] === 'inspector' ? { ...st, bars: { ...st.bars, active: { ...st.bars.active, [paneSide]: null } } } : st));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [paneSide, paneKind, paneSession?.id, paneState.userOpen?.n]);
  const isOver = (w: string): w is Over => (OVERS as readonly string[]).includes(w);
  /** Whether a covering view's side is folded away while it is the one open there. */
  const overFolded = (w: Over) => overOn(railOf[w]) === w && foldedAt(railOf[w]);
  const pressed = (w: string) => {
    if (isOver(w)) return overOpen[w];
    if (kindOf(w) === 'board') return overlay === 'board' || count(layout, 'board') > 0 || shownOn('left') === w || shownOn('right') === w;
    const sd = where(bars, w);
    return !!sd && shownOn(sd) === w;
  };
  /** Ticket 288 item 2 (needs 213): the Terminal icon with no session focused opens a shell in the project the window shows
   *  (the last session's; with none at all, in $HOME: the core fills an empty project for a shell, v25f F14 — never the New tab
   *  popover). The started session opens as a tab. Real-app 11-10 defect M: an ended session focused is never restarted from
   *  here (a resume replaced its tab); its tab's Restart / Resume stay the way to start it. Ticket 1037: the press still opens
   *  a new shell in its project (it said "has ended" and opened nothing: after an app restart every session is resumable). */
  const starting = useRef(false); // a second click while the first start is in flight starts nothing more
  const startTerminal = () => {
    if (starting.current) return;
    const c = windowCtx();
    const request = { kind: 'shell' as const, project: c.filesSession?.project ?? '', resume: null };
    starting.current = true;
    c.core
      .request(startSessionOp(request))
      .then(
        (r) => (r as { session?: Session }).session && open((r as { session: Session }).session.id),
        (e) => arrange.notify(t('exitWidgets.notStarted', { error: tipError(t, e) })),
      )
      .finally(() => (starting.current = false));
  };
  // Ticket 1020: a press on the modal's shade closes Settings (chrome/Overlay.tsx) before the click lands on the icon under it.
  const pressInSettings = useRef(false);
  useEffect(() => {
    const press = () => (pressInSettings.current = overlay === 'settings');
    window.addEventListener('pointerdown', press, true);
    return () => window.removeEventListener('pointerdown', press, true);
  }, [overlay]);
  const openOver = (w: Over) => (closePaneOn(railOf[w]), fold.unfold(DOCKS[railOf[w]]), putOver[w]({ open: true }));
  /** A bar icon's click (A02, A03, A04): open that widget in its sidebar, collapse it when it is the open one; Settings and Board open the modal (v25f). */
  const iconClick = (w: string) => {
    if (w === 'settings') return toggleSettings();
    if (w === 'layout') return editing ? void finish() : arrange.begin();
    // Ticket 1020, as VS Code's activity bar: a widget behind the Settings modal comes to the front on its icon's click,
    // and only a click while it is in front hides it.
    if (overlay === 'settings' || pressInSettings.current) {
      pressInSettings.current = false;
      if (overlay === 'settings') toggleSettings();
      if (pressed(w)) return;
    }
    // Owner lock: clicking any bar icon while Browser is full-size hands back first (restoring the saved slot width), then opens the clicked widget.
    if (paneSession && paneState.max[paneSession.id] && paneTab === 'browser') {
      handBackFromBar(paneSession.id);
      if (w === 'browser') return;
    }
    if (w === 'team') return teamAt.tab ? showTeamTab(teamFolder!) : teamSide && !overFolded(w) ? putTeam({ open: false }) : (openOver(w), focusTeam());
    if (w === 'schedules') return schedAt.tab ? showSchedTab() : schedSide && !overFolded(w) ? putSched({ open: false }) : (openOver(w), requestAnimationFrame(() => document.querySelector<HTMLElement>('.schedv button')?.focus()));
    if (w === 'history') return histAt.tab ? showHistTab() : histSide && !overFolded(w) ? putHist({ open: false }) : (openOver(w), requestAnimationFrame(() => document.querySelector<HTMLElement>('.histv-q input')?.focus()));
    if (kindOf(w) === 'terminal' && paneSession) {
      if (paneOn(termSide) === 'terminal') return paneClose(paneSession.id);
      clearBarSide(termSide);
      fold.unfold(DOCKS[termSide]);
      open(paneSession.id);
      if (blocked(paneSession)) return paneShow(paneSession.id, 'pty', true);
      return showShell(core, paneSession, sessions, (n) => arrange.notify(typeof n === 'string' ? n : n.text));
    }
    if (kindOf(w) === 'terminal') return void (current?.state === 'running' ? (open(current.id), arrange.notify(t('shell.terminalIcon.inCentre'))) : startTerminal());
    if (w === 'browser') {
      if (paneSession) {
        if (paneOn(browserSide) === 'browser') return paneClose(paneSession.id);
        clearBarSide(browserSide);
        fold.unfold(DOCKS[browserSide]);
        showYou(false);
        open(paneSession.id);
        return paneShow(paneSession.id, 'browser');
      }
      if (browserTab) return openBrowserTab();
      if (paneOn(browserSide) === 'browser') return showYou(false);
      closeOver(browserSide);
      fold.unfold(DOCKS[browserSide]);
      return showYou(true);
    }
    const sd = where(bars, w);
    const key = foldOf(w);
    // Dismiss a covering view (Team/Schedules/History or standalone Browser) before unfolding so we reveal `w`, not its cover.
    if (sd && overOn(sd) && bars.active[sd] === w) {
      closeOver(sd);
      if (key) fold.unfold(key);
      return;
    }
    if (sd === browserSide && paneState.you && !paneSession && bars.active[sd] === w) {
      showYou(false);
      if (key) fold.unfold(key);
      return;
    }
    if (key) return fold.unfold(key); // a Board zone the user placed and the fold hid comes back first
    // V2.5-38: a board placed in its bar's sidebar collapses there like any bar widget; otherwise the Board modal (v25f).
    if (kindOf(w) === 'board' && !Object.values(bars.active).includes(w)) return toggleBoard();
    if (sd) closePaneOn(sd);
    if (kindOf(w) === 'diff' && sd && bars.active[sd] !== w) return openDiff();
    const opening = !pressed(w);
    if (sd && opening) fold.unfold(DOCKS[sd]);
    showWidget(w, true);
    // rc2b-fb (coordinator item 8): the Search icon opens the panel with its field focused, as the palette's Search does;
    // Search is lazy-loaded, so signal Search's own autoFocus effect instead of querying before Suspense mounts.
    if (kindOf(w) === 'search' && opening) focusSearch();
  };
  /** The commands of a widget open it (never collapse it), unfolding a folded sidebar. */
  const openCmd = (w: string, toggleIt = false) => () => {
    const sd = where(bars, w);
    const key = foldOf(w);
    if (sd && overOn(sd) && bars.active[sd] === w) {
      closeOver(sd); // look v10 N10-S2-1: it was under the Team view (or Schedules), as iconClick
      if (key) fold.unfold(key);
      return;
    }
    if (sd === browserSide && paneState.you && !paneSession && bars.active[sd] === w) {
      showYou(false);
      if (key) fold.unfold(key);
      return;
    }
    if (key) return fold.unfold(key);
    showWidget(w, toggleIt);
  };
  showDecisions.current = openCmd('decisions');
  // The composer's context ring asks for the Inspector (inspector/open.ts); the widget then opens its Context section.
  const openInspectorRef = useRef(openCmd('inspector'));
  openInspectorRef.current = openCmd('inspector');
  const openFilesRef = useRef(openCmd('files'));
  openFilesRef.current = openCmd('files');
  useEffect(() => {
    const on = () => openInspectorRef.current();
    const files = () => openFilesRef.current();
    window.addEventListener(INSPECTOR_OPEN, on);
    window.addEventListener(FILES_SHOW, files);
    return () => {
      window.removeEventListener(INSPECTOR_OPEN, on);
      window.removeEventListener(FILES_SHOW, files);
    };
  }, []);
  const barTip = (w: string) => (TIP_KEY[w] ? t(TIP_KEY[w]) : WIDGET_LABEL(w));
  // LAYOUT D5b: arrangement changes. Every one is a step of the trail (undo toast, ⌘Z); the rules (the tree
  // stays, terminal / composer / answer strip stay in the main area) refuse with a reason.
  const moveIcon = (w: string, side: Side, index: number, zone?: Op) => {
    const reason = refuses(w, 'bar', t);
    if (reason) return arrange.notify(reason);
    // A widget lives in one place: one in a zone leaves it for the bar.
    const op: Op | undefined = zone ?? (!where(bars, w) && kindOf(w) !== 'terminal' && count(layout, kindOf(w) as Kind) > 0 ? { op: 'remove', kind: kindOf(w) as Kind } : undefined);
    const next = dropOnBar(bars, w, side, index);
    if (!next) return arrange.notify('No free slot: remove an icon or move one first');
    void arrange.commit(`${WIDGET_LABEL(w)} moved to the ${side} bar`, { bars: next, zone: op && (() => store.run(op, measureDom)) });
  };
  const removeIcon = (w: string) => {
    const reason = refuses(w, 'remove', t);
    if (reason) return arrange.notify(reason);
    const sd = where(bars, w);
    if (kindOf(w) === 'board' && sd) forgetView(sd); // V2.5-38: placed again, it starts from the bar's default view
    void arrange.commit(`${WIDGET_LABEL(w)} removed from its bar`, { bars: without(bars, w) });
  };
  const otherBar = (w: string) => {
    const sd = where(bars, w);
    if (!sd) return showWidget(w);
    const to: Side = sd === 'left' ? 'right' : 'left';
    // The same slot on the other bar (an occupied one swaps), else its first free one.
    const at = bars[to][slotOf(bars, w)!.index] === null ? slotOf(bars, w)!.index : (freeSlot(bars, to)?.index ?? slotOf(bars, w)!.index);
    moveIcon(w, to, at);
  };
  const lastOpen = useRef<Record<Side, string | null>>({ left: 'tree', right: null });
  useEffect(() => void (['left', 'right'] as Side[]).forEach((sd) => bars.active[sd] && (lastOpen.current[sd] = bars.active[sd])), [bars]);
  // One place hides and shows a side, whatever the route (the bar's button, the palette command, its key). Owner 11-21
  // (lane w43-tree; replaces real-app 11-10 defect J's "hide the folded side, show it folded again"): a side V1A-60 folded
  // away for a narrow window draws nothing, so its button reads "Show" and a press unfolds it, as its icon does. At
  // 1000 px the button did nothing one could see, twice.
  /** The fold key of a side whose sidebar is open but folded away, if any. */
  const foldedSide = (sd: Side) => (bars.active[sd] ? foldOf(bars.active[sd]) : undefined);
  // Ticket 399: a notice about one session (it has ended) never sits over another one.
  const toastSession = arrange.toast?.session;
  useLayoutEffect(() => void (toastSession && toastSession !== current?.id && arrange.dismiss()), [toastSession, current?.id]); // eslint-disable-line react-hooks/exhaustive-deps
  const toggleSide = (sd: Side) => {
    const over = overOn(sd);
    if (over && foldedAt(sd)) return fold.unfold(DOCKS[sd]);
    if (over) {
      closeOver(sd);
      if (!bars.active[sd]) return;
    }
    if (paneOn(sd)) return closePaneOn(sd);
    const key = foldedSide(sd);
    if (key) return fold.unfold(key);
    setSettings((st) => {
      const was = lastOpen.current[sd];
      const next = st.bars.active[sd] ? null : was && st.bars[sd].includes(was) ? was : (barIcons(st.bars, sd).find((w) => kindOf(w) !== 'board' && !PSEUDO.includes(w) && kindOf(w) !== 'terminal' && w !== HISTORY) ?? null);
      return { ...st, bars: { ...st.bars, active: { ...st.bars.active, [sd]: next } } };
    });
  };
  // v25-shell-chrome (ticket 283): the Sidebar widths and (ticket 1052) the Icon bar width live in the arrangement (`Bars.sidebarW`, `barW`), so
  // every layout keeps its own; changing them is not an arrangement step (no undo trail, no dirty mark). Ticket 997 L2 (rule A7):
  // each widget its own (`Bars.widgetW`); pane widgets keep their per-widget widths in pane/store (`widthKey`).
  const defaultPaneW = (otherPx: number) => Math.max(PANE_MIN, Math.round((window.innerWidth - 2 * BAR_W - otherPx) * PANE_SHARE));
  // Diff's default is a share of the room beside the other side; it is taken as Diff opens (and as the window is resized),
  // so hiding or folding that side leaves Diff as it is (real-app 11-10 defect J).
  const diffOpen = useRef<{ window: number; w: number } | null>(null);
  const widthOf = (sd: Side, b = bars, otherPx = 0) => {
    const pk = paneOn(sd, b);
    if (pk && paneSession && paneTab) return paneState.width[pk] ?? defaultPaneW(otherPx);
    const id = shownOn(sd, b);
    return b.widgetW?.[id ?? ''] ?? b.sidebarW?.[sd] ?? (id === 'diff' && diffOpen.current ? diffOpen.current.w : defaultWidth(id, window.innerWidth, otherPx));
  };
  /** The width side `sd` asks for beside `otherPx` px on the other side, 0 when it is closed. */
  const openW = (sd: Side, b: Bars, otherPx = 0) =>
    // Real-app 11-10: a side V1A-60 folded draws nothing, so it takes no room (it is still active).
    ((b.active[sd] || overOn(sd)) && !foldedAt(sd)) || !!paneOn(sd, b) ? Math.min(widthOf(sd, b, otherPx), maxWidth(window.innerWidth)) : 0;
  /** The other side's width as drawn: a default that is a share of the window (Diff) already leaves this side's width out. */
  const otherW = (sd: Side, b = bars) => openW(sd === 'left' ? 'right' : 'left', b, openW(sd, b));
  const diffSide = (['left', 'right'] as const).find((sd) => shownOn(sd) === 'diff');
  if (!diffSide) diffOpen.current = null;
  else if (diffOpen.current?.window !== window.innerWidth) diffOpen.current = { window: window.innerWidth, w: defaultWidth('diff', window.innerWidth, otherW(diffSide)) };
  const sidebarW = (sd: Side, b = bars) => {
    const o = otherW(sd, b);
    return Math.min(widthOf(sd, b, o), maxWidth(window.innerWidth, o));
  };
  /** `b` with the widget shown on side `sd` at width `w` (null: the default back); `b` as it is when that side shows none. */
  const withWidth = (b: Bars, sd: Side, w: number | null): Bars => {
    const id = shownOn(sd, b);
    if (!id) return b;
    // null stores the default, not a missing key: a missing key would fall back to the side's older width.
    const v = w === null ? defaultWidth(id, window.innerWidth, otherW(sd, b)) : Math.round(Math.min(maxWidth(window.innerWidth, otherW(sd, b)), Math.max(SIDEBAR_MIN, w)));
    return { ...b, widgetW: { ...b.widgetW, [id]: v } };
  };
  const setSidebarW = (sd: Side) => (w: number | null) => setSettings((st) => ({ ...st, bars: withWidth(st.bars, sd, w) }));
  /** The palette's Sidebars wider / narrower: the widget shown on each side one step. */
  const stepSidebarW = (dir: 1 | -1) =>
    setSettings((st) => ({ ...st, bars: (['left', 'right'] as Side[]).reduce((b, sd) => withWidth(b, sd, sidebarW(sd, st.bars) + dir * SIDEBAR_STEP), st.bars) }));
  /** The default width is stored as absent, so a bar dragged back to it is today's bar again. */
  const setBarW = (w: number | null) =>
    setSettings((st) => {
      const { barW: _old, ...rest } = st.bars;
      return { ...st, bars: w === null || w <= BAR_W ? rest : { ...rest, barW: w } };
    });
  /** A drag under the minimum closes the side; it reopens at the width it had before the drag. */
  const closeSide = (sd: Side, restore: number) =>
    setSettings((st) => ({ ...st, bars: { ...withWidth(st.bars, sd, restore), active: { ...st.bars.active, [sd]: null } } }));
  /** A drag released: on a bar, the remove area, a main zone, or somewhere it is refused. */
  const land = (l: Landing, src: DragSource) => {
    const w = src.widget;
    if (l.type === 'nest' || l.type === 'picker') return nest.land(w, l); // layout-b
    if (l.type === 'refuse') return arrange.notify(l.reason);
    if (l.type === 'bar') return moveIcon(w, l.side, l.index, 'from' in src ? { op: 'remove', zone: src.from, tab: src.tab + 1 } : undefined);
    if (l.type === 'remove') return removeIcon(w);
    if (l.error) return arrange.notify(l.error);
    // A widget lives in one place: a bar widget placed in the main area leaves its bar in the same step.
    if (kindOf(w) === 'board' && where(bars, w)) forgetView(where(bars, w)!); // V2.5-38: it leaves its bar
    if (where(bars, w) && !('from' in src)) void arrange.commit(`${WIDGET_LABEL(w)} moved to the main area`, { zone: () => store.run(l.op, measureDom), bars: without(bars, w) });
    else void runOp(l.op);
  };
  const iconKey = (e: ReactKeyboardEvent, w: string) => {
    const sd = where(bars, w);
    if (!sd) return;
    const i = slotOf(bars, w)!.index;
    const refocus = () => setTimeout(() => document.querySelector<HTMLElement>(`[data-icon="${CSS.escape(w)}"] .ai`)?.focus(), 50);
    if (e.altKey && e.key.startsWith('Arrow')) {
      e.preventDefault();
      if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
        const j = i + (e.key === 'ArrowUp' ? -1 : 1);
        if (j < 0 || j >= bars[sd].length) return;
        moveIcon(w, sd, j); // the next slot: an empty one takes it, an occupied one swaps
      } else {
        const to: Side = e.key === 'ArrowLeft' ? 'left' : 'right';
        if (to === sd) return;
        moveIcon(w, to, i); // the same slot of the other bar (an occupied one swaps)
      }
      refocus();
    } else if (e.key === 'Delete') {
      e.preventDefault();
      removeIcon(w);
    }
  };
  // rc2b-fb (needs 104/106: Settings is a wide centre view): while it is open, a composer zone has no session to write to; one
  // dragged to a size kept that band empty under Settings, so it steps aside until Settings closes (Layout edit shows it).
  const hidden = (n: Node) => fold.folded.includes(n.id);
  const grab = (source: DragSource) => (e: { button: number; preventDefault: () => void }) => {
    if (e.button !== 0) return;
    e.preventDefault();
    // PEEKSPLIT: outside edit mode a bar icon drags onto the session view as a split (bars move only in Layout, A09).
    if (!editing) return 'bar' in source ? setPeek(source.widget) : arrange.notify('Turn on Layout to move icons');
    setDrag(source);
  };
  const say = arrange.notify;
  const barHint = useCallback(() => say('Turn on Layout to move icons'), [say]);
  const endPeek = useCallback(() => setPeek(null), []);
  /** The open widget of a side, in its sidebar (V2.5-38: the Board too, once placed there; its view is the side's). */
  const sidebar = (sd: Side) => {
    const over = overOn(sd);
    if (over === 'team')
      return (
        <Sidebar side={sd} widget="team" width={sidebarW(sd)} other={otherW(sd)} onWidth={setSidebarW(sd)} onClose={(restore) => (setSidebarW(sd)(restore), putTeam({ open: false }))} t={t}>
          <TeamView core={core} t={t} folder={teamFolder} sessions={deciding} open={open} wt={windowCtx().wt} owner={owner} decide={windowCtx().decide} where="side" />
        </Sidebar>
      );
    if (over === 'schedules')
      return (
        <Sidebar side={sd} widget="schedules" width={sidebarW(sd)} other={otherW(sd)} onWidth={setSidebarW(sd)} onClose={(restore) => (setSidebarW(sd)(restore), putSched({ open: false }))} t={t}>
          <SchedulesView core={core} t={t} sessions={sessions} open={open} where="side" />
        </Sidebar>
      );
    if (over === 'history')
      return (
        <Sidebar side={sd} widget="history" width={sidebarW(sd)} other={otherW(sd)} onWidth={setSidebarW(sd)} onClose={(restore) => (setSidebarW(sd)(restore), putHist({ open: false }))} t={t}>
          <HistoryView core={core} t={t} sessions={sessions} open={open} where="side" settled={windowCtx().wt?.settled} places={windowCtx().wt?.list} projects={windowCtx().projects} />
        </Sidebar>
      );
    // Terminal, Browser and Preview render inside this side's single Sidebar slot.
    const pk = paneOn(sd);
    if (pk && paneSession && paneTab) {
      return (
        <Sidebar
          side={sd}
          widget={pk}
          width={sidebarW(sd)}
          other={otherW(sd)}
          minWidth={PANE_MIN}
          allowCloseDrag={false}
          hideHeader
          dividerProps={{ 'data-pane-divider': '', 'aria-label': t('sidePane.resize'), title: t('sidePane.resizeTip') }}
          onWidth={(w) => setPaneWidth(paneTab, w)}
          onClose={(restore) => (setPaneWidth(paneTab, restore), paneClose(paneSession.id))}
          t={t}
        >
          <SidePane core={core} session={paneSession} all={sessions} term={paneTerm} insert={insert} t={t} />
        </Sidebar>
      );
    }
    // Ticket 288: the user's own Browser takes the side of its icon until closed (or another widget opens there).
    if (pk === 'browser' && paneState.you && !paneSession)
      return (
        <Sidebar side={sd} widget="browser" width={sidebarW(sd)} other={otherW(sd)} hideHeader onWidth={setSidebarW(sd)} onClose={(restore) => (setSidebarW(sd)(restore), showYou(false))} t={t}>
          <BrowserSpaces initial={YOU_SPACE} sessions={windowCtx().sessions} insert={windowCtx().notes?.insert} to={windowCtx().notes?.name} t={t} />
        </Sidebar>
      );
    const w = bars.active[sd];
    if (!w || !bars[sd].includes(w)) return null;
    return (
      <Sidebar side={sd} widget={w} card={w === 'inspector' && card} width={sidebarW(sd)} other={otherW(sd)} onWidth={setSidebarW(sd)} onClose={(restore) => closeSide(sd, restore)} t={t}>
        {renderWidget(w, true, windowCtx(), sd, () => closeSide(sd, sidebarW(sd)))}
      </Sidebar>
    );
  };
  const iconInfo = (w: string): IconInfo => {
    // Ticket 1041: the bar has no labels, so while editing Layout's tint and its name in the tooltip ("Editing layout · Done") say it.
    if (w === 'layout') return { pressed: editing, folded: false, name: editing ? t('shell.layout.editing') : WIDGET_LABEL('layout'), tip: editing ? t('shell.layout.editing') : t('shell.tip.layout') };
    if (w === 'settings') return { pressed: overlay === 'settings', folded: false, tip: WIDGET_LABEL('settings') };
    const at = where(bars, w);
    const covered = !!at && bars.active[at] === w && !!overOn(at); // the view over it is the folded one
    const folded = isOver(w) ? overFolded(w) : !covered && !!foldOf(w);
    // Folded away it draws nothing, so its icon is not the open one's: the name says "(folded)".
    const open = pressed(w) && !folded;
    if (w === 'team') return { pressed: open, folded, tip: t('lead.team.open'), injected: true, count: teamNeeds, countSay: t('lead.tasks.needs', { n: teamNeeds }) };
    if (w === 'schedules') return { pressed: open, folded, tip: WIDGET_LABEL(w), injected: true, failed: schedFailed ? t('schedule.iconFailed') : undefined };
    if (w === 'history') return { pressed: open, folded, tip: WIDGET_LABEL(w) };
    const paneBadge = !!paneSession && ((kindOf(w) === 'terminal' && !!paneState.badge[paneSession.id]?.terminal) || (w === 'browser' && !!paneState.badge[paneSession.id]?.browser));
    return { pressed: open, folded, tip: barTip(w), waiting: waiting(w) || paneBadge };
  };
  const iconBar = (sd: Side) => (
    <IconBar
      side={sd}
      slots={sd === 'right' ? rightSlots : leftSlots}
      info={iconInfo}
      editing={editing}
      auto={bars.barsAuto === true && !editing /* ticket 1047: Layout edit needs the bars in place */}
      dragging={drag && 'bar' in drag ? drag.widget : null}
      onClick={iconClick}
      onRemove={removeIcon}
      onGrab={(w) => grab({ widget: w, bar: sd })({ button: 0, preventDefault: () => {} })}
      onKey={iconKey}
      width={bars.barW ?? BAR_W}
      compact={compactOf(bars.barW ?? BAR_W)}
      onWidth={setBarW}
      onAutoHide={sd === 'left' ? () => setSettings((st) => ({ ...st, bars: toggleBarsAuto(st.bars) })) : undefined /* ticket 1093: the Settings switch's setting */}
      autoOn={bars.barsAuto === true}
      sideOpen={((!!bars.active[sd] || !!overOn(sd)) && !foldedAt(sd)) || !!paneOn(sd)}
      t={t}
      onToggleSide={() => toggleSide(sd)}
    />
  );
  /** The view that covers a folded sidebar: the fold's note names it, not the widget under it. */
  const overFold = (key: string) => {
    const over = overOn(key === DOCKS.left ? 'left' : 'right');
    return over && (key === DOCKS.left || key === DOCKS.right) ? [WIDGET_LABEL(over)] : null;
  };
  return { overFold, moved1, openCmd, moveIcon, removeIcon, otherBar, toggleSide, land, hidden, grab, drag, setDrag, peek, barHint, endPeek, sidebar, iconBar, stepSidebarW };
}
