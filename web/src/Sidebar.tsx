// Tree C and AGENTS, each a layout widget (v1a-07b; default zones put the tree above AGENTS on the left). Tree rows
// never move while the pointer or keyboard focus is inside: the structure is frozen on entry and only bars, counts
// and dots update until it leaves (needs 49). Arrivals wait as a chip on the head row, answered rows stay dimmed.
// AGENTS puts running sessions first and holds its order the same way (V1A-59). A waiting session with no pending item is not in the head count
// (it counts rows, see buildTree) but still shows on the group bar and the AGENTS dot (needs 39).
import { ErrorDetails, tipError } from './errors';
import { createPortal } from 'react-dom';
import { Fragment, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKey, type ReactNode } from 'react';
import { failedIn, leadWorkers, byUrgency, cleanable, EXPAND_ALL, foldGroup, expandedList, groupFolded, leaves, place, rowState, sameKeys, urgencyOf, listedName, type Group, type Machine, type ProjectGroup, type RowState, type Worktree, type WorktreeFact } from './tree';
import { barePeer, sidebarTree } from './tree/allMachines';
import { asks, decisionLines, waitingCount } from './tree/decisions'; // V2-8e
import { openWaiting, setKnown } from './queue/Knock';
import { lateOf } from './queue/waiting';
import { HeadName, nameClass, Provider, RowSlot, WtRow } from './tree/RowIcon';
import { placeOf, stripSessions, urgentQueue, type Tone } from './tree/strip'; // ticket 388
import { JustRow } from './tree/DoneBars'; // ticket 1022 (replaces ticket 294's "N done" fold)
import { NoSession } from './tree/NoSessionLine';
import { noSession } from './tree/noSession';
import { ended, finishedAt, isJust, isToday, JUST_MS, nextMidnight, noteEnds } from './tree/finished';
import { enT, plural, type ProjectTree, type T } from './tree/state';
import { RenameField, type Worktrees } from './tree/worktrees'; // V2-8a
import './tree/tree.css';
import { SubViews, type SubViewsCtx } from './tree/SubViews';
import { useKids, type Nest } from './tree/kids'; // V2-CF4
import { HeadBars } from './tree/HeadBars';
import { MachineFilter, useTreeView, ViewMenu } from './tree/ViewMenu';
import { isHere } from './tree/joinRepos';
import { barTone, blockId, byProject, childrenOnMachine, liveKid, liveKids, machineOf, onMachine, pillTone, ringOf, rowSlot, sessionSlot, twinNames, type BarTone } from './tree/marks';
import { ProjectLocationButton } from './tree/LocationPopover';
import { kidRow } from './inspector/rows';
import { openInspector } from './inspector/open';
import { faceLink, multiMachine, THIS_MAC, useFleet } from './machines/fleet';
import { MachinePill, StateDot, dotOf } from './machines/MachinePill';
import { LEAD_FACE, openBots } from './bots/bots';
import { Face } from './bots/Face';
import { useOpenRuns } from './board/runs';
import { BrokenLeadRow, FailedRunRow } from './tree/TreeAlerts';
import { openHistory } from './history/history';
import './tree/tp2.css';
import { KidPeek, type Peek } from './tree/KidPeek'; // needs 169
import { Icon } from './icons/Icon';
import { useHeadHold } from './tree/headHold'; // TREEHEAD-FREEZE
import { foldOf, navKey as keyKind, navMove, ROW, rove, rowOf, treeRows } from './tree/keynav'; // V2.5-61
import { agentState, LOCAL_KEYS, noCheckout, shownStatus, status, withResumed, type Decision, type Session, type TreeState } from './types';
import { openNotes, useProjectNotes } from './projectnotes/projectNotes'; // lead structure F5
import { DocIcon } from './projectnotes/NotesView';
import { shortAge } from './stateDot';
import type { CoreClient } from './api';
import { askAddProject, askNew, type QuickKind } from './NewSession'; // v1a-59
import { useFeatureSetting } from './settings/useFeatureSetting';
import { DEFAULT_AGENT } from './settings/onboarding/state';
import { leadAgent } from './settings/agents/newDefaults';
import { ProjectIcon, ProjectTools } from './tree/ProjectTools'; // V2.5-15
import { isIdleParkEvent } from './chrome/idlePark';
import { useProjectDrag } from './tree/dragProject'; // needs 171

/** needs 49: with no pointer move or key inside the sidebar for this long, pending changes apply (a parked pointer must not freeze waiting items forever). */
const IDLE_MS = 5000;

/** V2-9a: the context menu, the palette and the group dialogs are opened from the tree and ride on its freeze: moving into one is not leaving. */
const overlay = (n: EventTarget | null) => n instanceof Element && !!n.closest('.cmenu, .palette, .tvpop');

import { botHere, leadOf, leadSeatMate, sitsHere, useTeam } from './lead/lead'; // ticket 990
import { leadRows } from './tree/leadRows';
import { coordinate, mayCoordinate, onStored } from './lead/coordinator'; // lead structure F1
import { readyLine } from './chat/readyLine';
import { useAcpNames } from './lead/level';
import { HomeGroup, homeMates } from './lead/HomeGroup';
export { sessionName } from './sessionNames'; // ticket 491: the naming rule moved there, shared with the card and strip
import { sessionName } from './sessionNames';
const withoutNotes = (session: Session): Session => ({ ...session, pending: asks(session.pending) });


interface Props {
  sessions: Session[];
  order: string[];
  current: string | null;
  collapsed: string[];
  onToggle: (project: string) => void;
  onOpen: (id: string) => void;
  onDecision?: (id: string) => void;
  /** Ticket 570: a click on a project's name shows that project's tabs. True when it had some; false, the click opens its main session as before. */
  onSelect?: (project: string) => boolean;
  /** Ticket 570: the project whose tabs the strip shows. */
  selected?: string | null;
  /** Ticket 570: the key that shows a project, as the chip it wears while ⌃ is held. */
  keyOf?: (project: string) => string;
  /** Ticket 377: the key that opens a session's tab, as the chip its row wears while ⌘ is held; empty when the session is not in the visible project's first nine tabs. */
  tabKeyOf?: (sessionId: string) => string;
  /** v1b-18: board decision items (kind `board`), placed by project. */
  board?: Decision[];
  /** V2-9a: groups, pins and fold state from tree.toml. */
  projects: ProjectTree;
  /** TREEROWS: what V2-8a and V2-8b know about each worktree, by path (PR state, folder gone, new). Empty today. */
  facts?: ReadonlyMap<string, WorktreeFact>;
  /** Opens Tidy for a project; without this callback, managed worktrees use the worktree dialog state. */
  onCleanUp?: (project: string) => void;
  /** V2-8a: the core's worktree list and the row actions (rename inline, remove, open, the progress rows). */
  wt?: Worktrees;
  /** D5b lane B: widgets nested under a project row as sub-views. Absent, the tree shows none. */
  subviews?: SubViewsCtx;
  /** V2-14c: the window text for the chosen language; absent, English. */
  t?: T;
  /** V2-CF4: the core client, for the session's sub-agent rows. Absent, none are shown. */
  core?: CoreClient;
  /** Ticket 1130 C1: the project row's "+" starts this agent in that folder at once. Absent, "+" opens New tab. */
  onStartIn?: (project: string, kind: QuickKind) => void;
}


export function Tree(p: Props) {
  const t = p.t ?? enT;
  const [defaultAgent] = useFeatureSetting(DEFAULT_AGENT);
  const lead = leadAgent(defaultAgent, p.sessions);
  const quickKind: QuickKind | undefined = lead === 'terminal' ? 'shell' : lead === 'claude' || lead === 'codex' || lead?.startsWith('acp:') ? (lead as QuickKind) : undefined;
  const [toolError, setToolError] = useState('');
  const [leadFailed, setLeadFailed] = useState(''); // the project whose "Lead from…" did not change the Lead
  // The view choices of the top row: the Level 2 toggle, `Group by` and the machine filter (tree/ViewMenu.tsx).
  const [view, setView] = useTreeView();
  const fleet = useFleet();
  const multi = multiMachine(fleet.machines);
  /** The filtered machine as a session names it ('' This Mac), or null for all machines. */
  const filterAt = multi && view.machine && fleet.machines.some((m) => m.id === view.machine) ? (view.machine === THIS_MAC ? '' : view.machine) : null;
  // V2-CF4: the transcript children are read only while the toggle shows them (one read per running session); hidden,
  // the sidebar sends no `subagents` read at all (the Inspector's Lineage reads its own session's). `now` is that read's clock.
  const { map: kids, now: kidsNow } = useKids(p.core as CoreClient, !!p.core && view.kids, p.sessions);
  // needs 169: the one sub-agent output panel (a transcript child's own rows, read only), and the status line it may leave.
  const [peek, setPeek] = useState<Peek | null>(null);
  const [kidNote, setKidNote] = useState('');
  const openKid = (session: string, k: Nest) => (setKidNote(''), setPeek({ session, kid: k }));
  // The panel belongs to its parent's row: it closes when that session is gone or no longer running.
  const peekGone = peek && !p.sessions.some((s) => s.id === peek.session && s.state === 'running');
  const flat = (list: Nest[]): Nest[] => list.flatMap((k) => [k, ...flat(k.kids ?? [])]);
  const peekKid = peek && (flat(kids.get(peek.session) ?? []).find((k) => k.id === peek.kid.id) ?? peek.kid); // its state word follows the row
  const listed = p.wt?.list;
  // Ticket 990 slice d: while a Home teammate exists, the Home folder's sessions sit in the Home group, not as a project.
  const team = useTeam(p.core as CoreClient, !!p.core);
  const failedRuns = useOpenRuns();
  const led = !!leadFailed && (!!leadOf(team, leadFailed) || !!team.coordinators?.[leadFailed]);
  useEffect(() => void (led && setLeadFailed('')), [led]);
  useEffect(() => onStored((project) => setLeadFailed((now) => (now === project ? '' : now))), []);
  const failure = toolError || (leadFailed && t('lead.coord.failed'));
  useEffect(() => setKnown(p.sessions), [p.sessions]); // the chat names a delivered message's sender (queue/Knock.tsx)
  useAcpNames(p.core, p.sessions.some((s) => s.kind === 'acp' && (!!s.level || !!s.project_lead)));
  // Ticket 1115 step 1: the seats a running lead staffed; they are its children (marks.ts `childOwners`).
  const workers = useMemo(() => leadWorkers(p.sessions, team, listed ?? []), [p.sessions, team, listed]);
  // Children (a `parent` link, or a seat a Lead staffed) leave the sidebar for the Inspector's Lineage; each keeps its own
  // asks and state, which bubble to its Lead's ring and pill and count on its project's bars.
  const quietSeats = p.sessions;
  const family = useMemo(() => leadRows(p.sessions, team, workers), [p.sessions, team, workers]);
  const { owners } = family;
  // Ticket 1130 C7: with no Home teammate too, the group lists the folder's sessions (under its set-up row).
  const treeSessions = useMemo(() => (team.home ? quietSeats.filter((s) => s.project !== team.home) : quietSeats), [team.home, quietSeats]);
  // Look 1117 v11 C NC6: with no Home teammate the Home folder is a project head; it reads "Home", never its folder's "home".
  const homeWord = t('assistants.title');
  const named = useMemo(() => (team.home ? { ...p.projects.tree, names: { [team.home]: homeWord, ...p.projects.tree.names } } : p.projects.tree), [team.home, p.projects.tree, homeWord]);
  const { live, layout } = useMemo(() => sidebarTree(treeSessions, p.order, p.board, named, listed ?? [], fleet.machines), [treeSessions, p.order, p.board, named, listed, fleet.machines]);
  const facts = p.wt?.facts ?? p.facts;
  const [held, setHeld] = useState<{ tree: Machine[]; items: Map<string, Decision[]>; pt: TreeState } | null>(null);
  // Only explicit edits refresh held rows. Background lists and adoptions can change facts while arrivals wait.
  useEffect(() => {
    setHeld((h) => h && { ...h, tree: live });
  }, [p.wt?.editRevision]); // eslint-disable-line react-hooks/exhaustive-deps
  const [leaving, setLeaving] = useState(false);
  const pointer = useRef(false);
  const focus = useRef(false);
  const timer = useRef<number>(0);
  const idle = useRef<number>(0);
  const hold = () => {
    window.clearTimeout(timer.current);
    setLeaving(false);
    window.clearTimeout(idle.current);
    idle.current = window.setTimeout(() => drop.current(true), IDLE_MS);
    if (!held) setHeld({ tree: live, items: new Map(byProject(live).map((g) => [blockId(g), g.items] as const)), pt: layout });
  };
  // Pending changes apply ~150 ms after leaving: answered rows fade out first, new ones fade in as they mount.
  const release = () => {
    // Ticket 625: a focused button that unmounts (the row's "Just deny") fires no blur, so the flag would hold the tree
    // frozen for good once the pointer leave had cleared the idle bound. Read where focus really is.
    if (focus.current && !aside.current?.contains(document.activeElement) && !overlay(document.activeElement)) focus.current = false;
    if (!held || pointer.current || focus.current) return;
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return setHeld(null);
    setLeaving(true);
    timer.current = window.setTimeout(() => (setHeld(null), setLeaving(false)), 150);
  };
  // Every way the pointer or focus can be lost without a leave/blur event also releases: window blur, page hidden,
  // pointercancel, the pointer leaving the window, and the idle bound above.
  const drop = useRef((_focusToo: boolean) => {});
  drop.current = (focusToo) => {
    window.clearTimeout(idle.current);
    pointer.current = false;
    if (focusToo) focus.current = false;
    release();
  };
  const aside = useRef<HTMLElement>(null);
  useEffect(() => {
    const away = () => drop.current(true);
    const onBlur = () => {
      if (!isIdleParkEvent()) away();
    };
    const gone = () => drop.current(false);
    const out = (e: PointerEvent) => e.relatedTarget === null && gone();
    const hidden = () => document.visibilityState === 'hidden' && away();
    window.addEventListener('blur', onBlur);
    document.addEventListener('visibilitychange', hidden);
    window.addEventListener('pointerout', out);
    document.documentElement.addEventListener('mouseleave', gone);
    return () => {
      window.removeEventListener('blur', onBlur);
      document.removeEventListener('visibilitychange', hidden);
      window.removeEventListener('pointerout', out);
      document.documentElement.removeEventListener('mouseleave', gone);
      window.clearTimeout(timer.current);
      window.clearTimeout(idle.current);
    };
  }, []);
  // Ticket 28 (5): an overlay (menu, palette, group dialog) rides on the freeze while it is open. When the last one closes, the
  // pointer and focus are read afresh: with neither in the tree the pending changes apply now, not after the idle bound.
  useEffect(() => {
    if (!held) return;
    let seen = false;
    let wait = 0;
    const ob = new MutationObserver(() => {
      if (document.querySelector('.cmenu, .palette')) return void (seen = true);
      if (!seen) return;
      seen = false;
      window.clearTimeout(wait);
      wait = window.setTimeout(() => {
        pointer.current = !!aside.current?.matches(':hover');
        focus.current = !!aside.current?.contains(document.activeElement);
        release();
      }, 0); // after the dialog's cleanup has put focus back
    });
    ob.observe(document.body, { childList: true, subtree: true });
    return () => (ob.disconnect(), window.clearTimeout(wait));
  }, [!held]); // eslint-disable-line react-hooks/exhaustive-deps
  const byId = withResumed(new Map(quietSeats.map((s) => [s.id, s])), quietSeats); // a resumed lead's merge card names its old id (look v13 B N13-S3-3)
  // Ticket 286 item 2: closing the session whose row holds focus ends the hold: the row goes (focus moves to its neighbour) and a
  // session that ended meanwhile shows. Without it the closed row stayed, with the tree frozen, until the idle bound.
  useEffect(() => {
    if (!held) return;
    const id = document.activeElement?.closest<HTMLElement>('.row.wt2')?.dataset.menuSession;
    // Ticket 1115 step 1: the core keeps a closed row listed (for Undo), so "closed" counts as gone here too; without it a
    // row closed from its own menu stayed in the tree while focus was in it.
    if (id && (byId.get(id)?.state ?? 'closed') === 'closed') drop.current(true);
  }, [p.sessions, held]); // eslint-disable-line react-hooks/exhaustive-deps
  // One project on several machines is one group here (marks.ts `byProject`): a later machine must not replace the first.
  const liveGroup = new Map(byProject(live).map((g) => [blockId(g), g] as const));
  const shown = held?.tree ?? live;
  const [openWt, setOpenWt] = useState<Set<string>>(new Set());
  // Groups, pins and folds hold still with the rows (a dissolve prunes fold keys, which would move them); the user's own
  // fold clicks below update the held copy as well, so they apply at once.
  // A group filed only on another machine has no local tree entry to update.
  const peerFolds = view.peerFolds ?? [];
  const saved = held?.pt ?? layout;
  const tree = peerFolds.length ? { ...saved, folded: [...saved.folded, ...peerFolds] } : saved;
  const setFolds = (folded: string[]) => setHeld((h) => h && { ...h, pt: { ...h.pt, folded } });
  // needs 171: a project dragged onto a group head is the user's own edit: the held rows take the core's answer at once.
  const ownEdit = useRef(false);
  useEffect(() => {
    if (!ownEdit.current) return;
    ownEdit.current = false;
    setHeld((h) => h && { ...h, pt: layout });
  }, [p.projects.tree]); // eslint-disable-line react-hooks/exhaustive-deps
  // F15: a project added (folder picked) or removed is the user's own act too: the held rows take it at once.
  const added = p.projects.tree.added?.join('\n') ?? '';
  useEffect(() => setHeld((h) => h && { ...h, tree: live, pt: layout }), [added]); // eslint-disable-line react-hooks/exhaustive-deps
  const pdrag = useProjectDrag(p.projects, t, () => (ownEdit.current = true));

  // Expand all: opens groups (one level; Alt also opens the clean-up folds) and the next press puts the prior
  // folding back. The prior folding lives in this window's memory only.
  // A refused edit puts the core's tree back; the held copy follows it.
  const notice = p.projects.notice;
  useEffect(() => {
    if (notice) setFolds(p.projects.tree.folded);
  }, [notice]);
  const prior = useRef<{ folded: string[]; peerFolds: string[]; wt: Set<string> } | null>(null);
  // Ticket 28 (3): the collapsed projects an Alt press opened. Window memory like `openWt`: the saved collapse list is not touched
  // (App's `onToggle` flips one project from its own copy, so several in a row would overwrite each other), and the next press clears it.
  const [deepOpen, setDeepOpen] = useState<ReadonlySet<string>>(new Set());
  const expandAll = useRef((_deep: boolean) => {});
  expandAll.current = (deep) => {
    const open = expandedList(tree);
    const now = prior.current;
    if (now && sameKeys(tree.folded, open)) {
      setFolds(now.folded);
      setView({ peerFolds: now.peerFolds });
      void p.projects.edit({ op: 'fold_set', folded: now.folded });
      setOpenWt(now.wt);
      setDeepOpen(new Set());
      prior.current = null;
      return;
    }
    // From the core's own list: the held copy may predate the first tree_get reply.
    prior.current = { folded: p.projects.tree.folded, peerFolds, wt: openWt };
    setView({ peerFolds: [] });
    setFolds(open);
    void p.projects.edit({ op: 'fold_set', folded: open });
    if (deep) {
      setOpenWt(new Set(live.flatMap((m) => m.groups.filter((g) => cleanable(g, facts ?? new Map()).length).map((g) => g.project))));
      setDeepOpen(new Set(live.flatMap((m) => m.groups.map((g) => g.project)).filter((project) => p.collapsed.includes(project))));
    }
  };
  useEffect(() => {
    const on = (e: Event) => expandAll.current(!!(e as CustomEvent<{ deep?: boolean }>).detail?.deep);
    window.addEventListener(EXPAND_ALL, on);
    return () => window.removeEventListener(EXPAND_ALL, on);
  }, []);
  const expanded = !!prior.current && sameKeys(tree.folded, expandedList(tree));

  // V2-8a: a managed worktree's row: F2 or a click on the selected row's name renames its label inline; Backspace or
  // Delete removes it; a row with no session is selected by a click and opened by a double-click or Enter.
  const managed = (path: string) => p.wt?.list.find((l) => l.path === path);
  const pressed = useRef(false);
  const nameTimer = useRef(0);
  // The row comes back once the editor unmounts: focus it after that commit.
  const refocusTo = useRef<string | null>(null);
  const refocus = (path: string) => void (refocusTo.current = `[data-wt="${CSS.escape(path)}"] button`);
  // V2.5-55: a main-folder session row has no worktree path; its button carries the session id.
  const refocusSession = (id: string) => void (refocusTo.current = `button.row.wt2[data-menu-session="${CSS.escape(id)}"]`);
  useEffect(() => {
    const sel = refocusTo.current;
    const el = sel && aside.current?.querySelector<HTMLElement>(sel);
    if (el) ((refocusTo.current = null), el.focus());
  });
  // V2.5-55: F2 on a focused main-folder row renames its session inline. The app's global keys run on window in the capture phase
  // and own F2 there (the tab's rename, keys.ts), so a row's onKeyDown never sees it: this listener is added when the tree mounts,
  // before the app's (which re-registers on each render), and answers first.
  const wtLive = useRef(p.wt);
  wtLive.current = p.wt;
  useEffect(() => {
    const onF2 = (e: KeyboardEvent) => {
      if (e.key !== 'F2' || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
      const a = document.activeElement;
      const id = a instanceof HTMLElement && aside.current?.contains(a) && a.matches('button.row.wt2[data-menu="treerow"]') ? a.dataset.menuSession : undefined;
      if (id) (e.preventDefault(), e.stopImmediatePropagation(), wtLive.current?.setRenamingSession(id));
    };
    window.addEventListener('keydown', onF2, true);
    return () => window.removeEventListener('keydown', onF2, true);
  }, []);
  // needs 171: "+N" is a button that shows the rows it counts in place; the key is the project or group it sits under. Not stored.
  const [moreOpen, setMoreOpen] = useState<ReadonlySet<string>>(new Set());
  // Ticket 1022: a project's finished sessions: those whose row stays for its 10 minutes, and the rest of today's (the
  // head's green bar). A row the owner moved to done has no 10 minutes, nor has a session that never had a row (`hasRow`).
  const settled = (s: Session) => !!p.wt?.settled.has(s.id);
  const finishedOf = (g: Pick<Group, 'main' | 'worktrees'>, now: number) => {
    const liveOf = (s: Session) => byId.get(s.id) ?? s;
    const done = (s: Session) => (ended(s) || settled(s)) && status(s) !== 'failed';
    const quiet = g.main.map(liveOf).filter(done);
    // Ticket 1063: a worktree row whose sessions all finished (none failed) leaves as well: at once when every one is closed
    // or its worktree record is gone (a closed session's folder must not bring the row back), else after the 10 minutes.
    // Merged work on this Mac that the finished line does not take keeps its row, unless the user moved all its sessions to done.
    const keeps = (w: Group['worktrees'][number]) => !w.sessions[0]?.machine && !!managed(w.path)?.facts?.merged && !facts?.get(w.path)?.merged && !w.sessions.every(settled);
    const rows = g.worktrees.filter((w) => w.sessions.length && w.sessions.every((s) => done(liveOf(s))) && !keeps(w));
    const fading = rows.filter((w) => managed(w.path) && !w.sessions.every((s) => liveOf(s).state === 'closed')).flatMap((w) => w.sessions.map(liveOf));
    // Ticket 1115 step 1: a session closed by hand, and a lead's worker, leave at once: no "just finished" row (History keeps them).
    // A child leaves with its Lead's Lineage (Previous agents): no "just finished" row and no place in the done bar.
    const justs = [...quiet.filter(hasRow), ...fading].filter((s) => !settled(s) && s.state !== 'closed' && !workers.has(s.id) && !owners.has(s.id) && isJust(s, now));
    return { justs, today: [...quiet, ...rows.flatMap((w) => w.sessions.map(liveOf))].filter((s) => !justs.includes(s) && !owners.has(s.id) && isToday(s, now)), rows: new Set(rows) };
  };
  // Ticket 1022: a finished session's end is noted as this window sees it; the tree draws again when a "just finished"
  // row's 10 minutes end, and each minute while one shows (its "N min").
  noteEnds(p.sessions, (s) => ended(s) || !!p.wt?.settled.has(s.id), !!p.core?.snapped);
  const [, setTick] = useState(0);
  const nextEnd = Math.min(nextMidnight(Date.now()), ...p.sessions.flatMap((s) => [(finishedAt(s) ?? -Infinity) + JUST_MS, lateOf(s).at]).filter((at) => at > Date.now()));
  const justShown = p.sessions.some((s) => isJust(s, Date.now()));
  useEffect(() => {
    const timer = window.setTimeout(() => setTick((n) => n + 1), Math.max(0, Math.min(nextEnd - Date.now(), justShown ? 60_000 : Infinity)));
    return () => window.clearTimeout(timer);
  });
  const headHold = useHeadHold();
  const moreBtn = (key: string, n: number, word: string) => {
    const open = moreOpen.has(key);
    return (
      <button type="button" className="more on" data-hint-quiet data-more={n} aria-expanded={open} onClick={() => setMoreOpen((s) => toggle(s as Set<string>, key))}>
        {open ? t('tree.showFewer') : word}
      </button>
    );
  };
  // Ticket 388 (replaces the needs 171 pills): a strip colour, the gathered strip and "]" / "[" go to one session. Only the folders
  // on the way open, in this window only, and the ones the app opened for the step before fold back (folds the user made stay).
  const [auto, setAuto] = useState<{ project?: string; group?: string }>({});
  const target = useRef<{ id: string; how: 'open' | 'focus'; tone?: Tone; at: number } | null>(null);
  const liveSessions = live.flatMap((m) => m.groups.flatMap((g) => [...g.main, ...g.worktrees.flatMap((w) => w.sessions)]));
  // Project notes (mockup F5): a row under the project once its notes exist.
  const notesByProject = useProjectNotes(live.flatMap((m) => m.groups.filter((g) => !barePeer(g)).map((g) => g.project)));
  const go = (s: Session, how: 'open' | 'focus', tone?: Tone) => {
    const g = live.flatMap((m) => m.groups).find((x) => [...x.main, ...x.worktrees.flatMap((w) => w.sessions)].some((y) => y.id === s.id));
    if (!g) return void (how === 'open' && s.project === team.home && p.onOpen(s.id)); // a Home session stands in no project
    const group = tree.groups.find((x) => x.projects.includes(g.project))?.name;
    const tabOnly = g.main.some((x) => x.id === s.id) && !owners.has(s.id) && !hasRow(byId.get(s.id) ?? s); // no folder to open: the head's bar stands for it
    setAuto(tabOnly ? {} : { project: p.collapsed.includes(g.project) && !deepOpen.has(g.project) ? g.project : undefined, group: group && groupFolded(tree, group) ? group : undefined });
    target.current = { id: family.rowFor(s.id), how, tone, at: Date.now() }; // a hidden child is drawn as its Lead's row
    if (how === 'open') p.onOpen(s.id);
  };
  const queue = urgentQueue(liveSessions);
  const walked = useRef<string | null>(null);
  const stepTo = (dir: 1 | -1) => {
    const at = queue.findIndex((s) => s.id === walked.current);
    return queue[at < 0 ? (dir > 0 ? 0 : queue.length - 1) : (at + dir + queue.length) % queue.length];
  };
  /** "]" and "[" walk the urgent queue while the sidebar has focus: the path opens and focus lands on the row. */
  const bracket = (e: ReactKey<HTMLElement>) => {
    // keyCode 229: WebKit's keydown right after compositionend (the IME's last key), not a "]" the user meant for the tree.
    if ((e.key !== ']' && e.key !== '[') || e.metaKey || e.ctrlKey || e.altKey || e.nativeEvent.isComposing || e.keyCode === 229 || !queue.length) return;
    // Keys from a dialog or menu portalled out of the tree still bubble here through React: they are not the tree's.
    if ((e.target as Element).closest('input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="dialog"], [role="menu"], .cmenu')) return;
    e.preventDefault();
    const s = stepTo(e.key === ']' ? 1 : -1);
    walked.current = s.id;
    go(s, 'focus');
  };
  /** needs 170 (1): the tip line of an unread session on this row. */
  const unreadLine = (sessions: Session[]) => (sessions.some((s) => p.projects.unreadSessions.has(s.id)) ? t('tree.status.unreadTip') : undefined);
  // F2 routes by the focused element (useGlobalKeys). WebKit (the app's webview) does not focus a button on a mouse click, so a
  // press on the row itself focuses it: F2 then renames the row, not the tab. Not a touch: its compat mouse events focus the row
  // after the pointer has left, which the row's tooltip (WtRow `hot`) relies on. A script focus in pointerdown comes before the
  // browser sees the mouse, so it would count as keyboard focus (:focus-visible: the ring and ⋯ over the row's time).
  const focusRow = (e: { target: EventTarget; pointerType: string }) => e.pointerType !== 'touch' && (e.target as Element).closest<HTMLElement>('.row.wt2')?.focus({ focusVisible: false });
  /** The machine the rows being drawn are read against ('' This Mac), and the Leads drawn there as context pins. `twins`:
   *  the names two machines share; `told`: the machine the head or the band already calls offline. Set by renderProject
   *  before it draws its rows; each row reads it when it is made. */
  const ctxNow: { machine: string; filter: string | null; pinned: ReadonlySet<string>; twins: ReadonlySet<string>; told: string | null } = { machine: '', filter: null, pinned: new Set(), twins: new Set(), told: null };
  /** Level 2: a Lead's running children in the row grammar, needs you first, then failed, then the longest working; its
   *  transcript subagents (read only while the toggle is on) after them, opening their read-only peek. */
  /** A session's running transcript subagents; read only while the toggle is on (the scale rule), so empty when it is off. */
  const runSubs = (id: string) => flat(kids.get(id) ?? []).filter((k) => !k.session && (k.state === 'working' || (k.state === 'unknown' && k.started_at !== undefined)));
  const localNames = useMemo(() => {
    const localName = fleet.machines.find((m) => m.local)?.name;
    return [localName, t('tree.thisMac'), ...LOCAL_KEYS].filter((v): v is string => typeof v === 'string');
  }, [fleet.machines, t]);
  const kidsOnMachine = (own: Session, machine: string) => family.leads(own).reduce((sum, lead) => {
    const core = childrenOnMachine(lead, machine, localNames);
    return sum + (core ?? liveKids(lead.id, p.sessions, owners).filter((k) => machineOf(k) === machine).length);
  }, 0);
  /** A Level 1 session with children (or a lead bot's seat): the live and failed ones the window knows, and the count its
   *  pill shows. A core that sends its own `children` count covers all nested descendants and running subagents. */
  const leadInfo = (own: Session) => {
    if (owners.has(own.id) || family.hidden.has(own.id)) return null;
    const groups = family.groups(own, view.kids ? (id) => runSubs(id).length : undefined);
    const n = groups.reduce((sum, g) => sum + g.n, 0);
    const needs = groups.reduce((sum, g) => sum + g.needs, 0);
    const kidList = groups.flatMap((g) => g.kids);
    return n > 0 || isLeadRole(own) ? { kidList, n, needs } : null;
  };
  const faceOf = (own: Session) => {
    const bot = botHere(own, team);
    return <Face t={t} face={bot?.face ?? LEAD_FACE} name={bot?.name ?? sessionName(own)} eyes={shownStatus(own) === 'working' ? 'work' : 'rest'} size={18} botId={own.teammate} sidecar={bot ? team.faces?.[bot.id] : undefined} linked={faceLink(fleet, own)} />;
  };
  const showLineage = (own: Session) => (p.onOpen(own.id), openInspector('lineage'));
  /** A Lead's or a bot's face, the state its row shows (its children read too) and the count that opens Lineage. */
  const marksOf = (own: Session, info = leadInfo(own)) => {
    const now = Date.now();
    const kidList = info?.kidList ?? [];
    return {
      lead: { mark: ringOf(own, kidList, now), face: family.isCurrent(own) && !own.teammate ? null : faceOf(own) },
      pill: info?.n ? { n: info.n, tone: pillTone(kidList, now, own.children), label: t('treeView.kids', { n: info.n }), onOpen: () => showLineage(own) } : undefined,
    };
  };
  const isOff = (machine: string) => fleet.machines.some((m) => m.id === machine && !m.local && !m.online);
  const whereOf = (machine: string) => {
    const at = fleet.machines.find((m) => (machine ? m.id === machine : m.local));
    return [t('machineUi.runsHere', { machine: machine || at?.name || t('tree.thisMac') }), at?.readOnly && t('treeView.readOnly'), isOff(machine) && t('treeView.offline')].filter(Boolean).join(' · ');
  };
  const pillOf = (name: string, machine: string) => <MachinePill name={name} readOnly={!!fleet.machines.find((m) => m.id === machine)?.readOnly} label={whereOf(machine)} />;
  const offPill = (machine: string) => <MachinePill name={machine} offline={t('treeView.offline')} label={whereOf(machine)} />;
  /** A row's machine: in its tooltip and label always, as a pill only when it is offline (`told`: the head or the band
   *  says so already) or when another machine's row has the same name. */
  const signOf = (machine: string, twin: boolean, told = false) => {
    if (!multi) return {};
    const away = isOff(machine);
    return { away, where: whereOf(machine), machine: away && !told ? offPill(machine) : twin ? pillOf(machine || fleet.machines.find((m) => m.local)?.name || t('tree.thisMac'), machine) : undefined };
  };
  const homeBots = homeMates(team);
  const isHomeBot = (s: Session) => homeBots.some((m) => sitsHere(s, m.id));
  // A hidden child's thread is open: its Lead's or bot's row is the selected one (the child has no row while the toggle is
  // off). A bot that another bot started has a row of its own at all times.
  const cur = p.current ? byId.get(p.current) : undefined;
  const frontRow = cur && !isHomeBot(cur) && !(view.kids && liveKid(cur)) ? family.rowFor(cur.id) : p.current;
  const isLeadRole = (s: Session) => family.isCurrent(s) || !!leadSeatMate(s, team);
  /** A main-folder session with a row: a Lead (it has children, or the place's lead seat), the coordinator, a bot's seat.
   *  Any other lives in the tab strip only; the head's bars count it and open it. */
  const hasRow = (s: Session) => !family.hidden.has(s.id) && (!!s.teammate || isLeadRole(s) || !!leadInfo(s));
  /** `ctx`: the machine filter or band the rows are drawn under; only that machine's children show there. A bot in the Bots
   *  group has a row of its own beside this one, so it is not drawn twice. */
  const kidsAt = (own: Session, ctx: string | null) => (view.kids ? liveKids(own.id, p.sessions, owners).filter((k) => (ctx === null || machineOf(k) === ctx) && !(own.project === team.home && isHomeBot(k))) : []);
  /** The children drawn with these rows, for `twinNames`: a child says its machine by the same rule as a Level 1 row. */
  const kidNames = (rows: Session[], ctx: string | null) => rows.flatMap((s) => kidsAt(s, ctx)).map((k) => ({ name: sessionName(k), machine: machineOf(k) }));
  const kidsBlock = (own: Session, ctx: string | null) => {
    const now = Date.now();
    const rank = (s: Session) => ['need', 'fail', 'work', 'idle', 'done', 'old'].indexOf(sessionSlot(s, now).mark);
    const mine = kidsAt(own, ctx).sort((a, b) => rank(a) - rank(b) || (a.attention.working_since || 0) - (b.attention.working_since || 0));
    const subs = ctx === null || machineOf(own) === ctx ? runSubs(own.id) : [];
    if (!mine.length && !subs.length) return null;
    return (
      <div key={`l2-${own.id}`} className="l2" data-owner={own.id} role="group" aria-label={t('treeView.kids', { n: mine.length + subs.length })}>
        {mine.map((k) => wtRow({ path: `main:${k.id}`, name: sessionName(k), sessions: [k] }, rowState({ path: k.cwd, name: sessionName(k), sessions: [k] }, [k], undefined, now, undefined, t, isLeadRole(k)), [k], k.id))}
        {subs.map((k) => {
          const r = kidRow(k, own, kidsNow);
          return (
            <button key={k.id} type="button" className="row wt2" data-mark={r.mark} data-kid={k.id} data-label={k.label} title={t('tree.subagents.open', { name: k.label })} onClick={() => openKid(own.id, k)}>
              <span className="ricon pm" aria-hidden>
                <Provider s={own} size={16} />
              </span>
              <span className="n">
                <span className={nameClass(k.label)}>{k.label}</span>
              </span>
              <RowSlot state={r.mark} ms={r.ms} asks={0} t={t} />
            </button>
          );
        })}
      </div>
    );
  };
  // `pre`: under a folded group the row is the only one for its project, so it names the project too (mockup ③ "lumen · rehfix").
  // `foot`: a folder of the line "No session", with its group's icon and what it holds in place of a session's.
  const wtRow = (w: Worktree, state: ReturnType<typeof rowState>, sessions: Session[], sid: string | undefined, folded = false, pre?: string, foot?: { icon: ReactNode; note: string }) => {
    const l = sessions[0]?.machine ? undefined : managed(w.path);
    const wt = p.wt;
    // V2.5-55 (needs 178 B1): a working or waiting main-folder session's own row (path `main:<id>`): its menu is `treerow`, F2 renames it.
    const main = w.path.startsWith('main:') && !!sid && !!wt && !l ? sid : undefined;
    const name = main && sessions[0] ? sessionName(sessions[0]) : w.name; // the live label: a rename shows at once, even while the tree holds still
    // Seventh look (B S3): a Claude and a Codex session named by the same first message read alike in the tree; each then
    // says its agent first, in the tab's own words ("codex · Read app.py…"). Words only: a row's icon stays its state.
    // Eighth look (B6-S3-3): "alike" is what a row can show. Two first messages that start with the same words ("Use no
    // connector or MCP tool. Run…" / "…Reply…") are cut to the same text, so names that share their first 20 characters count.
    const one = main ? sessions[0] : undefined;
    if (one?.label && p.sessions.some((o) => o.id !== one.id && o.project === one.project && o.kind !== one.kind && o.state !== 'closed' && sessionName(o).slice(0, 20) === name.slice(0, 20))) pre ??= one.kind;
    const selected = sessions.some((s) => s.id === p.current || s.id === frontRow) || (!sessions.length && !!l && wt?.selected === l.path); // a row with a session shows the active session, not a focus selection
    const pr = foot ? undefined : facts?.get(w.path)?.pr?.number;
    const live = sessions.map((s) => byId.get(s.id) ?? s);
    const count = live.reduce((n, s) => n + asks(s.pending).length, 0); // N12-S2-4: a background note is no ask to count
    const own = live.length === 1 ? live[0] : undefined;
    const info = own ? leadInfo(own) : null;
    const isLead = !!info;
    const now = Date.now();
    const marks = info && own ? marksOf(own, info) : undefined;
    const botFace = !info && own?.teammate && (own.machine || botHere(own, team)) ? faceOf(own) : undefined;
    const where = live[0] ? machineOf(live[0]) : '';
    // Drawn here, not in RowIcon.tsx: the pill brings its stylesheet, and the specs render RowIcon in Node.
    const twin = ctxNow.twins.has(name) || (!!own && sharedLeads.has(own.id));
    const sign = live.length ? signOf(where, twin, ctxNow.told === where) : {};
    const onCtx = info && own && ctxNow.machine !== null ? kidsOnMachine(own, ctxNow.machine) : 0;
    const pinned = own && ctxNow.pinned.has(own.id) ? t('treeView.pinTip', { n: onCtx, lead: where || t('tree.thisMac'), machine: ctxNow.machine || t('tree.thisMac') }) : undefined;
    const readySession = rowSlot(live, now).ready ? live.find((s) => shownStatus(s) === 'ready') : undefined;
    const slotLabel = readySession ? readyLine(t, readySession, isLeadRole(readySession)) : undefined;
    const make = (onOpen: (id?: string) => void) => <WtRow name={name} pre={pre} state={pr ? { ...state, pr } : state} sessionId={sid} jumpKey={sid ? p.tabKeyOf?.(sid) : undefined} selected={selected} count={count > 1 ? count : undefined} since={state.at || undefined} onOpen={onOpen} seat={sessions.length === 1 ? sessions[0] : undefined} cacheIds={sessions.map((s) => s.id)} sessions={live} {...marks} {...sign} face={foot?.icon ?? botFace} note={foot?.note} pinned={pinned} slotLabel={slotLabel} menu={l && wt ? 'worktree' : main ? 'treerow' : undefined} menuTitle={l && wt ? t('tree.rowMenuTitle', { name }) : main ? t('tree.sessionMenuTitle', { name }) : undefined} coordinator={own && family.isCurrent(own)} needs={info?.needs} t={t} />;
    const openIt = (late?: string) => {
      const id = late ?? sid;
      if (!id) return void (l && !l.missing && wt?.open(l.path));
      p.onOpen(id);
      if (late) openWaiting(late);
    };
    // V2-CF3: the row's menu from a visible, labelled control (a right-click is not the only way in); Q6 A14: every row with a menu.
    const more = (
      <button
        className="wtmore"
        data-hint-skip // ticket 389: hidden until hover; the right-click menu
        aria-label={t('tree.actionsFor', { name: main ? name : w.name })}
        aria-haspopup="menu"
        onClick={(e) => {
          const b = e.currentTarget.getBoundingClientRect();
          e.currentTarget.parentElement?.querySelector('.row.wt2')?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left, clientY: b.bottom }));
        }}
      >
        ⋯
      </button>
    );
    const wrap = (row: ReactNode) =>
      !l || !wt ? (
        // A row that is no managed worktree clears the selection: the menu and palette then act on its own project.
        <span className="wtwrap" onFocusCapture={() => wt?.select(null)} onContextMenu={() => wt?.select(null)} onPointerDown={focusRow}>
          {row}
          {main && more}
        </span>
      ) : (
        <span
          className="wtwrap"
          data-wt={l.path}
          onFocus={() => !sid && wt.select(l.path)} // a row with a session is the active session's: no selection to change
          onContextMenu={() => wt.select(l.path)} // the menu's row actions act on the selected worktree
          onPointerDown={(e) => {
            pressed.current = selected || document.activeElement?.closest('[data-wt]') === aside.current?.querySelector(`[data-wt="${CSS.escape(l.path)}"]`);
            focusRow(e);
          }}
          onKeyDown={(e) => {
            if (e.key === 'F2') (e.preventDefault(), wt.setRenaming(l.path));
            else if ((e.key === 'Backspace' || e.key === 'Delete') && !e.metaKey && !e.altKey && !e.ctrlKey) (e.preventDefault(), wt.remove(l.path));
          }}
          onClickCapture={(e) => {
            if ((e.target as Element).closest('.wtmore, .cpill-hit')) return;
            if (e.detail === 0) {
              // Enter or Space on the row
              if (!sid) (e.stopPropagation(), openIt());
              return;
            }
            if (e.detail >= 2) return window.clearTimeout(nameTimer.current);
            if (!sid) wt.select(l.path);
            // A row with a session opens it on a click (adopted session folders too); its label is renamed by F2 or the menu.
            if (!sid && (e.target as Element).closest('.n') && pressed.current) {
              e.stopPropagation();
              nameTimer.current = window.setTimeout(() => wt.setRenaming(l.path), 400);
            } else if (!sid) e.stopPropagation();
          }}
          onDoubleClick={() => (window.clearTimeout(nameTimer.current), openIt())}
        >
          {row}
          {more}
        </span>
      );
    if (main && p.core && wt?.renamingSession === main) {
      const core = p.core;
      return (
        <RenameField
          key={w.path}
          t={t}
          initial={name}
          field={t('tree.sessionLabelField')}
          hint={t('tree.sessionLabelHint')}
          onSave={async (label) => {
            if (!label) return t('tree.sessionNeedsName');
            try {
              await core.label(main, label);
              return null;
            } catch (e) {
              return tipError(t, e); // the field's tooltip (476)
            }
          }}
          onClose={() => (wt.setRenamingSession(null), refocusSession(main))}
        />
      );
    }
    if (l && wt?.renaming === l.path)
      return <RenameField key={w.path} t={t} initial={listedName(l, wt.sessions)} onSave={(label) => wt.rename(l.path, label)} onClose={() => (wt.setRenaming(null), refocus(l.path))} />;
    // Level 2 (the View menu's toggle): the Lead's running and failed children, one step in under its row.
    const under = !folded && view.kids && isLead && own ? kidsBlock(own, ctxNow.filter) : null;
    return (
      <Fragment key={JSON.stringify([where, w.path])}>
        {wrap(make((late) => (late ?? sid) && openIt(late)))}
        {under}
      </Fragment>
    );
  };
  const foldedState = (worktree: Worktree, session: Session) => {
    const clean = withoutNotes(session);
    return rowState(worktree, [clean], status(clean) === 'failed' ? undefined : facts?.get(worktree.path), undefined, undefined, t, isLeadRole(clean));
  };
  type FoldedRow = { group: Group; session: Session; worktree: Worktree; state: RowState };
  const foldedRows = (groups: Group[], ctx: string | null): FoldedRow[] => {
    const rows: FoldedRow[] = [];
    for (const group of groups) {
      const sessions = [...group.main, ...group.worktrees.flatMap((w) => w.sessions)];
      for (const session of sessions) {
        if (group.main.includes(session) && !hasRow(byId.get(session.id) ?? session)) continue; // a tab only: the group head's bars have it
        if (owners.has(session.id) || (ctx !== null && machineOf(session) !== ctx)) continue; // a child's ask is on its Lead and the bars
        const worktree = group.worktrees.find((w) => w.path === session.cwd) ?? { path: session.cwd, name: sessionName(session), sessions: [session] };
        const state = foldedState(worktree, session);
        if (state.tone === 'you' || state.kind === 'fail' || (family.isCurrent(session) && leadInfo(session)?.needs)) rows.push({ group, session, worktree, state });
      }
    }
    return rows.sort((a, b) => Number(b.state.kind === 'fail') - Number(a.state.kind === 'fail'));
  };
  const renderFolded = (rows: FoldedRow[], key: string) => {
    Object.assign(ctxNow, { twins: twinNames(rows.map((r) => ({ name: sessionName(r.session), machine: machineOf(r.session) }))), told: null });
    return (
    <>
      {rows.slice(0, moreOpen.has(key) ? rows.length : 2).map((r) => {
        const session = byId.get(r.session.id) ?? r.session;
        return (
          <div key={r.session.id} className="grp" data-project={r.group.name}>
            {wtRow({ ...r.worktree, name: sessionName(r.session) }, foldedState(r.worktree, session), [session], session.id, true, r.group.name)}
          </div>
        );
      })}
      {rows.length > 2 && moreBtn(key, rows.length - 2, t(rows.slice(2).some((r) => r.state.kind === 'fail') ? 'tree.more' : 'tree.moreWaiting', { n: rows.length - 2 }))}
    </>
    );
  };
  const renderProject = (frozenAll: Group, ctx: string | null = null, nobars = false) => {
              // Every seat of the project on every machine: the bars count these whatever the filter or band shows.
              const id = blockId(frozenAll);
              const full: Group = liveGroup.get(id) ?? frozenAll;
              const seats = [...full.main, ...full.worktrees.flatMap((w) => w.sessions)].map((s) => byId.get(s.id) ?? s);
              // A peer's bare head is display only. No folder, menu, drag or start target on this Mac.
              const places = new Set(seats.map(machineOf));
              const peers = full.addedOn?.filter((m) => m && !places.has(m) && (ctx === null || ctx === m)) ?? [];
              const homes = new Set([...places, ...(full.addedOn ?? [])]);
              const available = [...homes].some((m) => !isOff(m));
              const bare = available && ctx === null ? peers.filter((m) => !isOff(m)) : peers;
              if (barePeer(full) || (ctx && bare.includes(ctx) && !seats.some((s) => kidsOnMachine(s, ctx)))) return (
                <div key={id} className="grp" data-project={full.name} data-urgency={full.urgency} role="group" aria-label={full.name}>
                  <div className="row head">
                    <span className="chev" />
                    <span className="n" title={bare.map(whereOf).join('\n')}><b>{full.name}</b></span>
                    {!nobars && bare.map((m) => <Fragment key={m}>{isOff(m) ? offPill(m) : pillOf(m, m)}</Fragment>)}
                    {!nobars && full.items.some(d => d.peer) && <HeadBars sessions={[]} items={full.items} done={[]} merged={0} {...popMarks} name={full.name} onJump={(s) => p.onOpen(s.id)} t={t} />}
                    {tree.pins.includes(full.project) && <span className="pin-mark" role="img" aria-label={t('tree.pinned')}>⊤</span>}
                  </div>
                </div>
              );
              // A project whose rows all run on one other machine: an offline one is named once, on its head.
              const remoteOnly = multi && homes.size === 1 && !homes.has('') ? [...homes][0] : null;
              // Smart Lead pin: cut to one machine, a Lead elsewhere stays as a context pin only for its live workers there.
              const pinned = new Set(ctx === null ? [] : seats.filter((s) => machineOf(s) !== ctx && !owners.has(s.id) && kidsOnMachine(s, ctx) > 0).map((s) => s.id));
              const keep = (s: Session) => pinned.has(s.id);
              const g: Group = ctx === null ? full : onMachine(full, ctx, keep);
              const frozenGroup = ctx === null ? frozenAll : onMachine(frozenAll, ctx, keep, (s) => byId.get(s.id) ?? s); // held rows: the live machine
              ctxNow.machine = ctx ?? remoteOnly ?? '';
              ctxNow.filter = ctx;
              ctxNow.pinned = pinned;
              ctxNow.told = nobars ? ctx : remoteOnly;
              // A2 (look 1117): a hold keeps the order, never a worktree row whose folder and sessions are both gone.
              const structure = held ? { ...frozenGroup, worktrees: frozenGroup.worktrees.filter((w) => g.worktrees.some((x) => x.path === w.path) || w.sessions.some((s) => byId.has(s.id))) } : g;
              const collapsed = p.collapsed.includes(g.project) && !deepOpen.has(g.project) && auto.project !== g.project;
              // V2-8e: the asks that arrived while the rows hold still, for the head's "new N".
              const { fresh } = decisionLines(liveGroup.get(id)?.items ?? [], held ? (held.items.get(id) ?? []) : null);
              const folded = collapsed;
              const mainId = (structure.main.find((s) => !s.machine) ?? structure.worktrees.find((w) => w.sessions[0] && !w.sessions[0].machine)?.sessions[0] ?? structure.main[0] ?? structure.worktrees[0]?.sessions[0])?.id; // the menu acts on this one's folder
              const mainLive = structure.main.map((s) => byId.get(s.id) ?? s);
              const all = [...mainLive, ...structure.worktrees.flatMap((w) => w.sessions.map((s) => byId.get(s.id) ?? s))];
              // Who can lead this project: a session in a linked worktree of it would lead the worktree's own folder.
              const mayLead = all.filter((s) => s.project === g.project && (!s.machine || !!remoteOnly));
              // From the live group, not the frozen structure: the strip updates while the rows hold still (needs 49), and holds with the head's counts.
              const stripOf = stripSessions({ main: g.main.filter((s) => !p.wt?.settled.has(s.id)).map((s) => byId.get(s.id) ?? s) /* item 13: a row moved to done is no idle bar */, worktrees: g.worktrees.map((w) => ({ ...w, sessions: w.sessions.filter((s) => !p.wt?.settled.has(s.id)).map((s) => byId.get(s.id) ?? s) })) }, facts);
              // Ticket 419 (after 372): a limited session counts with waiting here too, as its group head's label counts it.
              const limited = stripOf.filter((s) => status(s) === 'limited').length;
              const failed = failedIn([g]);
              const counts = t('tree.counts', { running: all.filter((s) => agentState(s) === 'running').length, working: g.counts.working, waiting: g.counts.waiting + limited, attention: g.counts.attention });
              const shown = headHold.shown(id, { waiting: g.counts.waiting, failed, fresh, strip: seats, items: full.items }); // TREEHEAD-FREEZE: what the head drew when the hover or focus began
              // TREEROWS: one row per worktree. The order is the one at freeze (frozen sessions); the state shown is live.
              const now = Date.now();
              const { justs, rows: finishedRows } = finishedOf(structure, now);
              // Another Mac's block has no line, nor has a block cut to one machine: their folders keep today's rows.
              const none = noSession(ctx || (places.size && !places.has('')) ? [] : (listed ?? []).filter((l) => l.project === g.project), facts ?? new Map(), structure.worktrees, p.sessions, finishedRows, (s) => justs.some((j) => j.id === s.id), now);
              // The Lead and the bots of the main folder, read at freeze like the worktree rows (needs 49); a finished one leaves,
              // a failed one ended too but needs you, so it keeps its row.
              const mainRows = structure.main
                .filter((s) => hasRow(byId.get(s.id) ?? s) && (!(ended(s) || settled(s)) || status(s) === 'failed'))
                .map((s) => ({ path: `main:${s.id}`, name: sessionName(s), sessions: [s] }));
              const wtRows = [...mainRows, ...structure.worktrees].map((w) => {
                const machine = w.sessions[0]?.machine;
                const known = machine ? undefined : facts?.get(w.path);
                const fact = known?.merged && none.rows.has(w) ? { ...known, merged: undefined } : known; // merged work leaves the rows, but for a folder that keeps its row
                // Held, the row keeps its place but takes the live sessions of its folder: a shell restarted there names it (verify look, ticket 991 A7).
                const sessions = (g.worktrees.find((x) => x.path === w.path && x.sessions[0]?.machine === machine) ?? w).sessions.map((s) => byId.get(s.id) ?? s);
                const order = rowState(w, w.sessions, fact, now, unreadLine(w.sessions.map((s) => byId.get(s.id) ?? s)), t, w.sessions.some(isLeadRole));
                return { w, sessions, order, state: rowState(w, sessions, fact, now, unreadLine(sessions), t, sessions.some(isLeadRole)) };
              });
              const ordered = byUrgency(wtRows.map((r) => ({ ...r, state: r.order })));
              // Owner 11-17: the lead's row is the project's first row, whatever the urgency order says; the rest keep that order.
              const leads = (r: (typeof wtRows)[number]) => r.sessions.some(family.isCurrent) ? -1 : r.sessions.some((s) => leadInfo(byId.get(s.id) ?? s)) ? 0 : 1;
              const listedWt = ordered.filter((r) => !leaves(r.state) && (!finishedRows.has(r.w) || none.rows.has(r.w)) && (!none.line.has(r.w.path) || r.w.sessions[0]?.machine)).map((r) => wtRows.find((x) => x.w === r.w)!).sort((a, b) => leads(a) - leads(b));
              // Two levels: a row whose sessions are all children has no sidebar row (Lineage, or Level 2 under its Lead), but
              // for a folder that keeps its row after they ended.
              const shownWt = listedWt.filter((r) => !(r.sessions.length > 0 && r.sessions.every((s) => owners.has(s.id))) || (none.rows.has(r.w) && !r.sessions.some(liveKid)));
              ctxNow.twins = twinNames(shownWt.map((r) => ({ name: r.w.path.startsWith('main:') && r.sessions[0] ? sessionName(r.sessions[0]) : r.w.name, machine: r.sessions[0] ? machineOf(r.sessions[0]) : '' })).concat(kidNames(shownWt.flatMap((r) => r.sessions), ctx)));
              const projRuns = !ctx && !remoteOnly ? failedRuns.filter((r) => r.project === g.project) : [];
              const projLead = !ctx && !remoteOnly ? leadOf(team, g.project) : undefined;
              const leadSeats = projLead ? p.sessions.filter((s) => sitsHere(s, projLead.id) && s.state !== 'closed') : [];
              const leadMissing = !!projLead && p.projects.away[g.project] === 'missing';
              const leadFailed = !!projLead && leadSeats.length > 0 && leadSeats.every((s) => status(s) === 'failed');
              const brokenLead = leadMissing || leadFailed;
              const leadRowShown = !!projLead && shownWt.some((r) => r.sessions.some((s) => sitsHere(s, projLead.id)));
              // The head's bars and its folded wash read every seat (hidden children too), never the filtered rows.
              const wash = folded ? (seats.some((s) => barTone(s) === 'need' || (s.children?.needs_you ?? 0) > 0) ? 'need' : seats.some((s) => barTone(s) === 'fail' || (s.children?.failed ?? 0) > 0) || brokenLead || projRuns.length > 0 ? 'fail' : undefined) : undefined;
                            const onClean = p.onCleanUp ? () => p.onCleanUp!(g.project) : p.wt ? () => p.wt!.setAsk({ kind: 'tidy', project: g.project }) : undefined;
              const noneRow = (path: string, icon: ReactNode, title: string) => {
                const [l, pr] = [managed(path)!, facts?.get(path)?.merged?.pr ?? facts?.get(path)?.pr?.number];
                const { uncommitted = 0, ahead = 0 } = l.facts ?? {};
                const holds = none.line.get(path) === 'dirty' ? plural(t, 'diff.head.files', uncommitted) : none.line.get(path) === 'unmerged' && ahead ? plural(t, 'noSession.commits', ahead) : '';
                const note = [pr && `#${pr}`, holds].filter(Boolean).join(' · ');
                return wtRow({ path, name: listedName(l, p.sessions), sessions: [] }, { kind: 'idle', tone: 'idle', tip: [title, none.line.get(path) === 'unmerged' && ahead ? `${note} · ${t('noSession.unproved')}` : note] }, [], undefined, false, undefined, { icon, note });
              };
              const remote = isHere(full, tree.added) ? undefined : all.find((x) => x.machine)?.machine;
              const twinHead = remoteOnly && allGroups.some((o) => blockId(o) !== id && o.name === g.name && (!seatsOf(o).length || seatsOf(o).some((s) => machineOf(s) !== remoteOnly))); // two projects that are not linked
              const plusKind = !remote && p.onStartIn ? quickKind : undefined;
              const plusName = plusKind === 'claude' || plusKind === 'codex' ? t('firstUse.rowPlus', { agent: plusKind === 'codex' ? 'Codex' : 'Claude', name: g.name }) : t('tree.newSession', { name: g.name });
              const open = (sessions: Session[]) => (sessions.find((s) => status(s) === 'waiting') ?? sessions.find((s) => status(s) === 'failed') ?? sessions.find((s) => status(s) === 'working') ?? sessions.find((s) => agentState(s) === 'running') ?? sessions[0])?.id;
              return (
                <div key={id} className="grp" data-urgency={g.urgency} data-project={g.name} role="group" aria-label={t('tree.projectLabel', { name: g.name, urgency: t(`mw.status.${g.urgency}`) })}>
                  <div className="row head" data-wash={wash} data-project-path={g.project} onPointerDown={(e) => pdrag.start(e, g.project, g.name)} {...headHold.bind(id, { waiting: g.counts.waiting, failed, fresh, strip: seats, items: full.items })} /* not onFocus: that would replace the hold's */ onFocusCapture={p.projects.readAway} onContextMenu={() => (p.projects.setMenuProject(g.project), p.projects.readAway(), p.wt?.select(null))} aria-current={structure.main.some((s) => s.id === p.current) ? 'true' : undefined} data-selected={p.selected === g.project ? '' : undefined}>
                    <button className="chev" data-hint-quiet aria-expanded={!collapsed} aria-label={t(collapsed ? 'tree.expand' : 'tree.collapse', { name: g.name })} onClick={() => (auto.project === g.project ? setAuto((a) => ({ ...a, project: undefined })) : deepOpen.has(g.project) ? setDeepOpen((s) => toggle(s as Set<string>, g.project)) : p.onToggle(g.project))}>
                      <Icon name={folded ? 'chevron-right' : 'chevron-down'} size={10} />
                    </button>
                    <HeadName name={g.name} path={remoteOnly ? `${g.project}\n${whereOf(remoteOnly)}` : g.project} data-hint-kind="project" data-menu={`project${mainId ? '' : '-empty'}${mainId && remote ? '-remote' : ''}${tree.groups.some((tg) => tg.projects.includes(g.project)) ? '' : '-loose'}`} data-menu-session={mainId} data-menu-project={g.project} data-menu-title={g.name} onClick={() => (p.onSelect?.(g.project) ? undefined : mainId ? p.onOpen(mainId) : askNew(g.project))}>
                      {p.core && <ProjectIcon core={p.core} project={g.project} />}
                      <b>{g.name}</b>
                    </HeadName>
                    {remoteOnly && !nobars && (isOff(remoteOnly) ? offPill(remoteOnly) : twinHead && pillOf(remoteOnly, remoteOnly))}
                    {!nobars && bare.filter(isOff).map((m) => <Fragment key={m}>{offPill(m)}</Fragment>)}
                    {tree.pins.includes(g.project) && (
                      <span className="pin-mark" role="img" aria-label={t('tree.pinned')} title={t('tree.pinned')}>
                        ⊤
                      </span>
                    )}
                    <span className="r" role="group" aria-label={counts} title={counts} />
                    {!g.apart && p.keyOf?.(g.project) && <kbd className="kbd pjkey" aria-hidden>{p.keyOf(g.project)}</kbd>}
                    {/* ko/ v2-8a-groups.html G2: a muted "main" after the counts when the main folder has a session */}
                    {/* Look 1117 v7 (S2-3): not for a folder under no repository (it has no checkout, and "main" read as its branch); v13 Home S3-5: nor one gone from disk */}
                    {structure.main.some((s) => !noCheckout(s)) && <span className="d">{t('tree.main')}</span>}
                    {/* One persistent live region: it exists empty before the text changes, so "new N" is announced. The group header's serves a folded group only: open, the project's own chip says it (ticket 28 (4)). After "main", as the mockup's "1 new" mark. */}
                    <span className="chip" role="status" aria-live="polite" aria-label={fresh > 0 ? plural(t, 'tree.newWaiting', fresh) : undefined} data-shown={shown.fresh !== fresh ? (shown.fresh > 0 ? t('tree.newChip', { n: shown.fresh }) : '') : undefined}>
                      {fresh > 0 ? t('tree.newChip', { n: fresh }) : ''}
                    </span>
                    {!nobars && <HeadBars items={shown.items} sessions={shown.strip ?? seats} done={finishedOf(full, now).today} merged={cleanable(full, facts ?? new Map()).length} {...popMarks} name={g.name} onJump={(s, tone) => go(s, 'open', PULSE[tone])} onClean={onClean} onHistory={() => openHistory(g.project)} t={t} />}
                    {/* V2.5-15: Open in editor and Set icon, hover buttons like "+" */}
                    {p.core && <ProjectTools core={p.core} project={g.project} name={g.name} onError={setToolError} t={t} />}
                    {!g.apart && <ProjectLocationButton project={g.project} name={g.name} branch={facts?.get(g.project)?.branch} seats={seats} worktrees={g.worktrees} fleet={fleet} core={p.core} t={t} onNew={(machine) => askNew(fleet.machines.find((m) => m.alias === machine)?.projects[g.project] ?? g.project, undefined, machine)} />}
                    {/* F15: an added project with no session leaves the tree the way it came: its own remove */}
                    {!all.length && tree.added?.includes(g.project) && (
                      <button className="ptool pdrop" aria-label={t('tree.removeAdded', { name: g.name })} title={t('tree.removeAdded', { name: g.name })} onClick={() => void p.projects.edit({ op: 'add', project: g.project, added: false })} />
                    )}
                    {/* v1a-59: start a session in this project. Ticket 1130 C1: here, with an agent on, "+" starts the default agent at once;
                        a remote project (that machine's own accounts) and no agent on keep New tab. */}
                    <button className="padd" aria-label={plusName} title={plusName} onClick={() => (plusKind ? p.onStartIn?.(g.project, plusKind) : askNew(g.project, undefined, remote))} />
                    {/* UXFIX (a): the same New worktree flow as the project menu */}
                    {p.wt && (
                      <button className="padd wtadd" aria-label={t('tree.newWorktree', { name: g.name })} title={t('tree.newWorktree', { name: g.name })} onClick={(e) => { e.currentTarget.focus(); const r = e.currentTarget.getBoundingClientRect(); p.wt?.setAsk({ kind: 'create', project: g.project, anchor: { top: r.top, bottom: r.bottom, left: r.left, right: r.right } }); }}>
                        <Icon name="git-branch" size={14} />
                        <span className="vh">{t('tree.worktreeAdd')}</span>
                      </button>
                    )}
                  </div>
                  {!folded && (
                    <div className="guide">
                      {projLead && (leadMissing || (leadFailed && !leadRowShown)) && (
                        <BrokenLeadRow lead={projLead} missing={leadMissing} t={t} onOpen={() => (leadSeats[0] ? p.onOpen(leadSeats[0].id) : openBots(projLead.id))} />
                      )}
                      {projRuns.map((r) => (
                        <FailedRunRow key={`run:${r.id}`} run={r} t={t} />
                      ))}
                      {/* A Lead is always the first Level 1 row of its project block, under every filter and grouping. */}
                      {shownWt.filter((r) => leads(r) <= 0).map((r) => wtRow(r.w, r.state, r.sessions, open(r.sessions)))}
                      {!g.apart && notesByProject[g.project] && (
                        <button type="button" className="row wt2 idle notes-row" data-notes-row={g.project} onClick={() => openNotes(g.project)}>
                          <span className="ricon nicon" aria-hidden>
                            <DocIcon size={12} />
                          </span>
                          <span className="n">{t('pnotes.row')}</span>
                          <span className="tm">{t('pnotes.updated', { time: shortAge(Date.now() - notesByProject[g.project].updated) })}</span>
                        </button>
                      )}
                      {/* Then the main folder's bots, the rows that just finished, and the worktrees; each part in urgency order. */}
                      {shownWt.filter((r) => leads(r) === 1 && mainRows.includes(r.w)).map((r) => wtRow(r.w, r.state, r.sessions, open(r.sessions)))}
                      {justs.map((s) => <JustRow key={`just:${s.id}`} s={s} now={now} t={t} onOpen={() => p.onOpen(s.id)} />)}
                      {shownWt.filter((r) => leads(r) === 1 && !mainRows.includes(r.w)).map((r) => wtRow(r.w, r.state, r.sessions, open(r.sessions)))}
                      {p.wt?.creating
                        .filter((c) => c.project === g.project)
                        .map((c) => (
                          <span key={`creating-${c.key}`} className="row wt2 idle creating" data-mark="work" role="status" aria-label={t('tree.creatingLabel', { name: c.name })}>
                            <span className="ricon pm" aria-hidden><Provider size={16} /></span>
                            <span className="n">{c.name}</span> <span className="dim">{t('tree.creating')}</span>
                          </span>
                        ))}
                      {/* Lead structure F1: the coordinator session closed; the place says so until the user names another. */}
                      {g.project !== team.home && !leadOf(team, g.project) && !team.coordinators?.[g.project] && team.gone?.[g.project] && (
                        <div className="lead-suggest" data-coordinator-gone data-hint-quiet>
                          <span>{t('lead.coord.gone', { project: g.name })}</span>
                          {p.core && (() => {
                            const pick = mayCoordinate(team, p.sessions, mayLead.find((s) => s.id === p.current) ?? null) ? mayLead.find((s) => s.id === p.current)! : mayLead.find((s) => mayCoordinate(team, p.sessions, s));
                            return pick && (
                              <button className="btn" title={sessionName(pick)} onClick={() => (setToolError(''), setLeadFailed(''), p.onOpen(pick.id), void coordinate(p.core as CoreClient, team, p.sessions, pick, t, () => setLeadFailed(g.project)))}>
                                {t('lead.coord.fromAny')}
                              </button>
                            );
                          })()}
                        </div>
                      )}
                      <SubViews project={g.project} name={g.name} ctx={p.subviews} t={t} />
                      {none.line.size > 0 && <NoSession line={none.line} row={noneRow} onCleanUp={() => p.wt?.setAsk({ kind: 'tidy', project: g.project })} t={t} />}
                    </div>
                  )}
                </div>
              );
  };

  // V2.5-61 (ticket 194): arrows walk the drawn rows, Left and Right fold, Enter on a project head folds it (other rows'
  // Enter is their own click). Keys from a field, a menu, a popover or a row's own buttons are not rows: they pass.
  const nav = useRef<HTMLElement>(null);
  const roving = useRef<Element | null>(null);
  useEffect(() => void (nav.current && (roving.current = rove(nav.current, roving.current))));
  // Ticket 388: after the folders on the way have opened, the target row is drawn: bring it into view and mark it.
  useEffect(() => {
    const to = target.current;
    if (to && Date.now() - to.at > 2000) return void (target.current = null); // never drawn (the session went): no late jump
    const el = to && nav.current && placeOf(nav.current, to.id);
    if (!to || !el) return;
    target.current = null;
    el.scrollIntoView({ block: 'nearest' });
    if (to.how === 'focus') {
      // Ticket 462: the walk's own quiet mark (tree.css `[data-walk]`), until focus leaves the row.
      el.dataset.walk = '';
      el.addEventListener('blur', () => delete el.dataset.walk, { once: true });
      return el.focus();
    }
    el.dataset.pulse = to.tone;
    window.setTimeout(() => delete el.dataset.pulse, 1000);
  });
  const navKey = (e: ReactKey<HTMLElement>) => {
    if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || e.nativeEvent.isComposing) return;
    const { els, rows } = treeRows(e.currentTarget);
    const kind = keyKind(e.key);
    const at = els.indexOf((kind === 'move' ? rowOf(e.target as Element) : e.target) as HTMLElement); // an arrow on a head's chevron moves from that head
    if (at < 0) return;
    if (kind === 'enter') return void (els[at].matches('.row.head > button.n') && (e.preventDefault(), foldOf(els[at])?.toggle()));
    if (kind !== 'move') return;
    e.preventDefault(); // the keys never scroll the tree under the row
    const m = navMove(rows, at, e.key);
    if (m && 'focus' in m) els[m.focus].focus();
    else if (m) foldOf(els[m.toggle])?.toggle();
  };

  const edit = p.projects.edit;
  const toggleFold = (key: string, present: boolean) => {
    const next = (keys: string[]) => present ? keys.filter((k) => k !== key) : [...keys, key];
    if (!p.projects.tree.groups.some((g) => foldGroup(g.name) === key)) return setView({ peerFolds: next(peerFolds) });
    setFolds(next(saved.folded));
    void edit({ op: 'fold', key, folded: !present });
  };
  /** What the head bars' popover draws for a row, in the sidebar's own marks; its context machine is This Mac. */
  const popMarks = {
    owners,
    onDecision: p.onDecision,
    leadOf: (s: Session) => {
      const info = leadInfo(s);
      return info ? { face: faceOf(s), n: info.n, label: t('treeView.kids', { n: info.n }), onOpen: () => showLineage(s) } : null;
    },
    machineOf: (s: Session) => (multi && s.machine ? pillOf(s.machine, s.machine) : null),
  };
  const renderPlaced = (pg: ProjectGroup, ctx: string | null = null, nobars = false) => {
    const name = pg.name ?? '';
    const folded = pg.name !== null && groupFolded(tree, pg.name) && auto.group !== pg.name;
    const groups = [...pg.pinned, ...pg.open];
    const inner = folded ? renderFolded(foldedRows(groups, ctx), `group:${name}`) : groups.map((g) => renderProject(g, ctx, nobars));
    if (pg.name === null) return <div key="~ungrouped">{inner}</div>;
    const members = new Set(groups.map(blockId));
    const mine = [...members].map((m) => liveGroup.get(m)).filter((g): g is Group => !!g);
    const liveItems = mine.flatMap((g) => g.items).sort((a, b) => a.observed_at - b.observed_at);
    const frozenItems = held ? [...members].flatMap((m) => held.items.get(m) ?? []).sort((a, b) => a.observed_at - b.observed_at) : null;
    const { fresh } = decisionLines(asks(liveItems), frozenItems && asks(frozenItems));
    // The header's bar and counts follow the live projects while the rows hold still (needs 49).
    const sessions = mine.flatMap((g) => [...g.main, ...g.worktrees.flatMap((w) => w.sessions)]).map(withoutNotes);
    const states = sessions.map(status);
    const waiting = asks(liveItems).length + sessions.filter((s) => s.attention.waiting && !s.pending.length).length;
    const urgency = urgencyOf(waiting ? [...states, 'waiting'] : states);
    const counts = t('tree.countsGroup', { working: sessions.filter((s) => shownStatus(s) === 'working').length, waiting: waiting + states.filter((s) => s === 'limited').length, attention: states.filter((s) => s === 'failed' || s === 'stale').length });
    // FIDELITY BAR (needs 130, mockup ③; open too, needs 196): a group head carries its project rows' strips merged, in the same
    // urgency order and cap as a project's, so the group reads at a glance without opening it.
    // Ticket 388: one bar per session of its projects, no cap (3 or more of a colour are one bar and the number).
    const foldClick = () => (auto.group === name ? setAuto((a) => ({ ...a, group: undefined })) : toggleFold(foldGroup(name), folded));
    const first = groups[0];
    const mainId = first?.main[0]?.id ?? first?.worktrees[0]?.sessions[0]?.id;
    return (
      <div key={`g:${name}`} className="pgrp" data-folded={folded || undefined} data-urgency={urgency} data-group={name} role="group" aria-label={t('tree.projectLabel', { name, urgency })}>
        <div className="row ghead" data-hot={pdrag.drag?.over === name ? '' : undefined} onContextMenu={() => first && p.projects.setMenuProject(first.project)} data-menu={mainId ? 'group' : undefined} data-menu-session={mainId}>
          <button className="chev" aria-expanded={!folded} aria-label={t(folded ? 'tree.expandGroup' : 'tree.collapseGroup', { name })} onClick={foldClick}>
            <Icon name={folded ? 'chevron-right' : 'chevron-down'} size={10} />
          </button>
          <button className="n" onClick={foldClick} title={t('tree.groupTitle', { name, projects: plural(t, 'tree.projects', members.size) })}>
            <b>{name}</b>
          </button>
          <span className="r" role="group" aria-label={counts} title={counts}>
            <span className="chip" role="status" aria-live="polite" aria-label={folded && fresh > 0 ? plural(t, 'tree.newWaiting', fresh) : undefined}>
              {folded && fresh > 0 ? t('tree.newChipGroup', { n: fresh }) : ''}
            </span>
          </span>
          {/* Mockup ③ ".d": how many projects the folded group holds, where a project head shows "main". */}
          {folded && <span className="d">{plural(t, 'tree.projects', members.size)}</span>}
          {/* A group head's bars sum its projects' seats, hidden children included, and their finished sessions of today. */}
          {!nobars && <HeadBars items={liveItems} sessions={sessions.map((s) => byId.get(s.id) ?? s)} done={mine.flatMap((g) => finishedOf(g, Date.now()).today)} merged={mine.reduce((n, g) => n + cleanable(g, facts ?? new Map()).length, 0)} {...popMarks} name={name} onJump={(s, tone) => go(s, 'open', PULSE[tone])} t={t} />}
          {pdrag.drag?.over === name && <span className="droplabel" role="status">{t('tree.drag.over', { group: name })}</span>}
        </div>
        {/* needs 130: the folded body contains only the shared waiting-row budget. */}
        <div className="gbody">
          {inner}
        </div>
      </div>
    );
  };

  // The machine views (tree/ViewMenu.tsx): a session names its machine by alias, '' on This Mac.
  const keyOf = (m: { local: boolean; id: string }) => (m.local ? '' : m.id);
  const seatsOf = (g: Group) => [...g.main, ...g.worktrees.flatMap((w) => w.sessions)].map((s) => byId.get(s.id) ?? s);
  // Two machines may each have a current Lead for the same checkout, even with distinct titles.
  const sharedLeads = new Set<string>();
  if (multi) for (const g of liveGroup.values()) {
    const leads = seatsOf(g).filter(family.isCurrent);
    if (new Set(leads.map(machineOf)).size > 1) for (const lead of leads) sharedLeads.add(lead.id);
  }
  /** A plain folder's head with nothing left under it: no git there as the core read it now, every session it had has ended,
   *  no row, question or failure, and nothing the user filed it under. History and Settings still list it. */
  const emptyPlain = (g: Group) => {
    const [seats, { justs, rows }] = [seatsOf(g), finishedOf(g, Date.now())];
    const now = p.projects.tree; // not the held copy: a pin from another window counts at once
    const filed = now.pins.includes(g.project) || !!now.names?.[g.project] || now.groups.some((tg) => tg.projects.includes(g.project));
    const line = !!notesByProject[g.project] || !!team.gone?.[g.project] || !!p.subviews?.nest[g.project]?.length || !!p.wt?.creating.some((c) => c.project === g.project) || failedRuns.some((r) => r.project === g.project);
    return p.projects.noGit.has(g.project) && seats.length > 0 && !filed && !line && !g.items.length && !justs.length && g.worktrees.every((w) => rows.has(w)) && seats.every((s) => !s.machine && ended(s) && status(s) !== 'failed');
  };
  // While the rows hold still a head that empties stays; one that was hidden comes back at once.
  const gone = useRef<ReadonlySet<string>>(new Set());
  const empty = new Set([...liveGroup.values()].filter(emptyPlain).map(blockId));
  if (!held) gone.current = empty;
  const allGroups = byProject(shown).filter((g) => !(gone.current.has(blockId(g)) && empty.has(blockId(g))));
  // The Home folder's seats sit in the Home group, not in a project, and still count for their machine.
  const homeSeats = team.home ? p.sessions.filter((s) => s.project === team.home && s.state !== 'closed' && !s.account_tab && !s.side_chat) : [];
  const everySeat = [...liveSessions, ...homeSeats];
  const peerItems = (at: string) => (p.board ?? []).filter(d => d.peer?.machine === at);
  const loadOf = (at: string) => {
    const on = everySeat.filter((s) => machineOf(s) === at && s.state !== 'closed');
    return { need: waitingCount(on, peerItems(at)), active: on.filter((s) => barTone(s) === 'work').length };
  };
  // An added project belongs to its machine even when it has no seats there.
  const onIt = (g: Group, at: string) => g.addedOn?.includes(at) || seatsOf(g).some((s) => machineOf(s) === at) || (at === '' && !g.addedOn?.length && seatsOf(g).length === 0);
  const hiddenBy = (at: string) => allGroups.filter((g) => !onIt(g, at) && !seatsOf(g).some((s) => !owners.has(s.id) && kidsOnMachine(s, at) > 0));
  const machineNote = (at: string) => {
    const off = hiddenBy(at);
    if (!off.length) return null;
    const need = off.flatMap(seatsOf).filter((s) => barTone(s) === 'need').length;
    return (
      <p className="mnote" role="note">
        {t('treeView.hidden', { n: off.length })}
        {need > 0 && <> · <span data-tone="need">{t('treeView.hiddenNeeds', { n: need })}</span></>}{' '}
        <button type="button" className="btn" onClick={() => setView({ machine: null })}>{t('treeView.showAll')}</button>
      </p>
    );
  };
  const projectsAt = (at: string | null) => (at === null ? allGroups : allGroups.filter((g) => !hiddenBy(at).includes(g)));
  /** The Home folder's finished sessions of today, for the Bots head and the machine bars: a closed one has no row there. */
  const homeDone = finishedOf({ main: p.sessions.filter((s) => !!team.home && s.project === team.home && !s.account_tab && !s.side_chat), worktrees: [] }, Date.now()).today;
  const homeCtx = (twins: ReadonlySet<string>) => Object.assign(ctxNow, { machine: '', filter: null, pinned: new Set(), twins, told: null });
  /** The Bots head carries the bars too, as a project's. */
  const homeRuns = failedRuns.filter((r) => !allGroups.some((g) => g.project === r.project));
  const homeGroup = (core: CoreClient, bars = true) => (
    <>
      <HomeGroup
        t={t} core={core} team={team} sessions={p.sessions} current={frontRow} onOpen={p.onOpen} marksOf={marksOf} signOf={signOf}
        owners={owners} kidNames={(rows) => kidNames(rows, null)}
        kidsOf={(s, twins) => (homeCtx(twins), view.kids ? kidsBlock(s, null) : null)}
        rowOf={(s, state, twins) => (homeCtx(twins), wtRow({ path: `main:${s.id}`, name: sessionName(s), sessions: [s] }, state, [s], s.id))}
        bars={bars && <HeadBars sessions={homeSeats.map((s) => byId.get(s.id) ?? s)} done={homeDone} merged={0} {...popMarks} name={t('assistants.title')} onJump={(s) => p.onOpen(s.id)} t={t} />}
      />
      {homeRuns.map((r) => (
        <FailedRunRow key={`run:${r.id}`} run={r} t={t} />
      ))}
    </>
  );
  /** A band's four bars: every seat on its machine, hidden children included, its finished sessions of today and the merged
   *  worktrees a clean can take there (never on a read-only link or an offline machine). */
  const bandBars = (m: (typeof fleet.machines)[number]) => {
    const at = keyOf(m);
    const groups = [...liveGroup.values()];
    const now = Date.now();
    const merged = m.online && !m.readOnly ? groups.map((g) => ({ project: g.project, n: cleanable(onMachine(g, at), facts ?? new Map()).length })).filter((x) => x.n) : [];
    // A clean is one project's dialog: with merged worktrees in several projects the band offers none, each head does.
    const one = merged.length === 1 ? merged[0].project : null;
    const onClean = one === null ? undefined : p.onCleanUp ? () => p.onCleanUp!(one) : p.wt ? () => p.wt!.setAsk({ kind: 'tidy', project: one }) : undefined;
    return (
      <HeadBars
        sessions={everySeat.map((s) => byId.get(s.id) ?? s).filter((s) => machineOf(s) === at)}
        items={peerItems(at)}
        done={[...groups.flatMap((g) => finishedOf(onMachine(g, at), now).today), ...homeDone.filter((s) => machineOf(s) === at)]}
        merged={merged.reduce((n, x) => n + x.n, 0)}
        {...popMarks}
        name={m.name}
        onJump={(s, tone) => go(s, 'open', PULSE[tone])}
        onClean={onClean}
        t={t}
      />
    );
  };
  const machineBands = () => {
    const bands = fleet.machines.filter((m) => filterAt === null || keyOf(m) === filterAt).map((m) => ({ m, groups: projectsAt(keyOf(m)), home: m.local && !!team.home && !!p.core }));
    const drawn = bands.filter((b) => b.groups.length || b.home);
    const empty = bands.length - drawn.length;
    return (
      <>
        {drawn.map(({ m, groups, home }) => (
          <div key={m.id} role="group" aria-label={m.name} data-machine={m.id}>
            <div className="mach">
              <StateDot state={dotOf(m)} />
              <span>{m.name}</span>
              {(m.local || !m.online || m.readOnly) && <span className="tvtag mtag">{t(m.local ? 'treeView.home' : !m.online ? 'treeView.offlineTag' : 'treeView.readOnly')}</span>}
              {bandBars(m)}
            </div>
            {home && p.core && homeGroup(p.core, false)}
            {place(groups, tree).map((pg) => renderPlaced(pg, keyOf(m), true))}
          </div>
        ))}
        {filterAt !== null && machineNote(filterAt)}
        {empty > 0 && <p className="mnote">{t('treeView.noSessions', { n: empty })}</p>}
      </>
    );
  };
  return (
    <aside
      ref={aside}
      className="dock l"
      aria-label={t('tree.root')}
      data-held={held ? 'true' : 'false'}
      data-leaving={leaving ? 'true' : undefined}
      onPointerEnter={() => ((pointer.current = true), hold())}
      onPointerMove={() => ((pointer.current = true), hold())}
      onPointerLeave={(e) => !overlay(e.relatedTarget) && drop.current(false)}
      onPointerCancel={() => drop.current(false)}
      onKeyDown={(e) => ((focus.current = true), hold(), bracket(e))}
      onFocus={() => ((focus.current = true), hold())}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node) && !overlay(e.relatedTarget)) {
          focus.current = false;
          release();
        }
      }}
    >
      <div className="ph">
        <span className="grip" aria-hidden>
          ⋮⋮
        </span>
        <span className="pht">
          <span>{t('tree.projectsTitle')}</span>
        </span>
        <span className="r">
          {multi && (
            <MachineFilter
              machines={fleet.machines}
              value={filterAt === null ? null : view.machine}
              load={(id) => loadOf(id === THIS_MAC ? '' : id)}
              elsewhere={filterAt !== null && (everySeat.some((s) => machineOf(s) !== filterAt && barTone(s) === 'need') || !!p.board?.some(d => d.peer && d.peer.machine !== filterAt))}
              onPick={(id) => setView({ machine: id })}
              t={t}
            />
          )}
          <ViewMenu view={view} set={setView} multi={multi} t={t} />
          <button className="btn sm addproj" title={t('tree.addProjectHint')} onClick={() => askAddProject()}>
            {t('tree.addProject')}
          </button>
          <button className="xall" data-hint-quiet aria-pressed={expanded} title={t('tree.expandAllHint')} onClick={(e) => expandAll.current(e.altKey)}>
            {t(expanded ? 'tree.restore' : 'tree.expandAll')}
          </button>
        </span>
      </div>
      {pdrag.drag && createPortal(<div className="pdrag glass" aria-hidden style={{ left: pdrag.drag.x + 10, top: pdrag.drag.y + 10 }}>{pdrag.drag.name}</div>, document.body)}
      {failure && (
        <div className="gname">
          <p className="err" role="alert">
            {failure}{' '}
            <button className="btn" onClick={() => (setToolError(''), setLeadFailed(''))}>
              {t('tree.dismiss')}
            </button>
          </p>
        </div>
      )}
      {kidNote && (
        <div className="gname">
          <p role="status" data-kid-note="">
            {kidNote}{' '}
            <button className="btn" onClick={() => setKidNote('')}>
              {t('tree.dismiss')}
            </button>
          </p>
        </div>
      )}
      {peek && !peekGone && p.core && (
        <KidPeek
          core={p.core}
          peek={peek}
          kid={peekKid!}
          onClose={() => setPeek(null)}
          onParent={(note) => (setPeek(null), setKidNote(note))}
          t={t}
        />
      )}
      {notice && (
        <div className="gname">
          <div className="err" role="alert">
            {notice.text}{' '}
            <button
              className="btn"
              onClick={(e) => {
                // The button goes away under the focus and sends no blur: blur it, or the sidebar keeps holding the old tree.
                if (notice.retry) e.currentTarget.blur();
                // Retry asks for the tree now: the hold (pointer over the sidebar) must not keep the old one up to the idle bound.
                if (notice.retry) setHeld(null);
                (notice.retry ? p.projects.reload : p.projects.dismiss)();
              }}
            >
              {t(notice.retry ? 'tree.retry' : 'tree.dismiss')}
            </button>
            <ErrorDetails t={t} details={notice.details} />
          </div>
        </div>
      )}
      <nav ref={nav} className="tree" aria-label={t('tree.projectsTitle')} onKeyDown={navKey} onFocus={(e) => e.target.matches(ROW) && (roving.current = rove(e.currentTarget, e.target))}>
        {shown.length === 0 && (
          <p className="empty">
            {t('tree.empty')}{' '}
            <button className="btn" onClick={() => askAddProject()}>
              {t('landing.addProject')}
            </button>
          </p>
        )}
        {/* A filter on another machine hides Home: its seats run on This Mac. */}
        {(!multi || view.groupBy === 'project') && !filterAt && team.home && p.core && homeGroup(p.core)}
        {/* One Mac, or Group by Project: one list of projects with no machine chrome; a filter hides rows, never the bars' counts. */}
        {(!multi || view.groupBy === 'project') && (
          <>
            {place(projectsAt(filterAt), tree).map((pg) => renderPlaced(pg, filterAt))}
            {filterAt !== null && machineNote(filterAt)}
          </>
        )}
        {/* Group by Machine: one band per machine, in the fleet's order; the band adds no indent. */}
        {multi && view.groupBy === 'machine' && machineBands()}
      </nav>
    </aside>
  );
}

/** The row a bar jumps to glows in that bar's colour for a second (tree.css `[data-pulse]`). */
const PULSE: Record<BarTone, Tone> = { need: 'o', fail: 'r', work: 'b', done: 'g' };

export function orderSessions(sessions: Session[], order: string[]) {
  const rank = new Map(order.map((id, i) => [id, i]));
  return [...sessions].sort((a, b) => (rank.get(a.id) ?? 1e9) - (rank.get(b.id) ?? 1e9));
}

function toggle(set: Set<string>, key: string) {
  const next = new Set(set);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  return next;
}
