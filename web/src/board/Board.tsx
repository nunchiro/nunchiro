// Board widget (▦, spec-v1b B4; ticket 16). Polls `board_snapshot` every second while visible. While the pointer or
// focus is inside, the shown board is frozen like the tree (needs 26): arrivals count as "new N" until it leaves.
import { sideChatGone } from '../tree';
import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import { composing } from '../keys';
import type { Decision, Session } from '../types';
import { CardEditor, type CardDraft } from './CardEditor';
import { ColumnEditor } from './ColumnEditor';
import { useCardDrag } from './drag';
import { dropNeighborsForIndex } from './drop';
import { actionable, arrange, columnTitle, keyOf, link, remember, loadPrefs, movable, placeCard, savePrefs, SETTINGS, withColumn, type BoardSettings, type Card, type Column, type Snapshot } from './model';
import { CardView, type CardCtx } from './CardView';
import { LaneGrid } from './Columns';
import { tasksChanged } from '../lead/tasks';
import { CliLine, ColourKey, Coordinator, SearchField, Strip } from './Strip';
import { ViewOptions } from './ViewOptions';
import { cardCount, WatchCard, WatchGrid } from './WatchGrid';
import { useFleet, type FleetMachine } from '../machines/fleet';
import { useProjectName } from '../tree/projectNames';
import { MissionStrip } from './Missions';
import { isProjectLane, ProjectLaneHead } from './LaneRoad';
import { ProjectRoad } from './ProjectRoad';
import { PlaceButtons } from './PlaceButtons';
import { PlanDetail } from './PlanDetail';
import { Order } from './Relations';
import { RoadAddCard } from './RoadAddCard';
import { RoadCard } from './RoadCard';
import { RoadPanels } from './RoadPanels';
import { useRoadDrag } from './roadDrag';
import { RoadLines, useRoadRelations } from './RoadLines';
import { peerRoads, WHY, withPeers } from './peerRoads';
import { roadCards, shownWaits, type Placement } from './road';
import { useRoad, type RoadStart } from './useRoad';
import { buildWatchLanes, findPlaced, orderProjects, planAllProjects, revealDeferred, useRoads } from './useRoads';
import { fetchDaily, freshOf, lastDaily, onDaily } from '../digest/digest';
import { coordinatorOf } from '../lead/coordinator';
import { hasLead, useTeam } from '../lead/lead';
import { useRoom } from '../room/room';
import type { DecisionDraft } from './CardDetailExtras';
import { WatchDetail } from './WatchDetail';
import { BUCKETS, bucketOf, byRecent, type Bucket } from './watch';
import { aged, archivedIn, broken, coordinator, isDone, lanes as laneList, matchesQuery, passes } from './tasks';
import { isTypingTarget, registerBoardShortcuts, type BoardShortcut } from './shortcuts';
import { CENTRE, loadView, MODES, saveView, type View } from './views';
import { EditPanel, Pencil } from './EditPanel';
import { ListView } from './ListView';
import { DonePeriod } from './DonePeriod';
import { ProjectSelect } from './ProjectSelect';
import { useOpenRuns, withRuns } from './runs';
import './board.css';
import { push as pushUndo } from '../undo/store';
import { makeT, type Key } from '../i18n';
import { openLink } from '../terminal/links';
import { openExternal, webUrl } from '../sandbox/link';
import { BOARD_OPEN } from '../decisions/useDecisionJump';
import { BOARD_PANEL, cardlessWaiting, clearBoardConv, clearBoardProject, clearRequest, requestedBoardConv, requestedBoardProject, requestedCard, shareBoard, snapshotRequest, takeBoardPanel } from './useBoardRail';
import { AllProjectsLeadRows, ProjectLeadStrip, ProjectWayCard } from './ProjectLead';
import { useDigest } from '../lead/homeDigest';
import { CARD_EVENT, registerBoard, type CardEvent, type CardOp } from './cardMenu';
import { lineError, rawError } from '../errors';
import type { WindowCtx } from '../layout/windows';

/** V2-14e: `t` as App makes it; a Board placed without one shows English. */
export type T = (key: Key, args?: Record<string, string | number>) => string;
const ENGLISH: T = makeT('en', 'en');
const NO_RUNS: Card[] = [];
const NO_OWNER: Decision[] = [];

/** Zone ids of the two bars' sidebars (App passes the side). */
const BAR_SIDES = ['left', 'right'];
const ROAD_LANES = 'lanes', DROP_CELL = 'cell';

/** `zone`: the id of the zone the widget sits in; its saved view (lane key, filters, fields, density) is kept under it. `roots`: this Mac's projects: one can have a plan and no card yet. */
export function Board({ core, sessions, owner: ownerList = NO_OWNER, roots, pins, onOpen, t = ENGLISH, zone = CENTRE, term, decide, wt }: { core: CoreClient; sessions: Session[]; owner?: Decision[]; roots?: string[]; pins?: string[]; onOpen: (id: string) => void; t?: T; zone?: string; term?: (id: string) => ReactNode; decide?: (id: string) => void; wt?: WindowCtx['wt'] }) {
  const [live, setLive] = useState<Snapshot | null>(null);
  const [view, setView] = useState<View>(() => loadView(zone));
  const [viewZone, setViewZone] = useState(zone);
  if (viewZone !== zone) (setViewZone(zone), setView(loadView(zone)));
  const [editing, setEditing] = useState(false);
  const [held, setHeld] = useState<Snapshot | null>(null);
  const [prefs, setPrefs] = useState(loadPrefs);
  const [editor, setEditor] = useState<{ card: Card | null; column: string } | null>(null);
  const [columnsOpen, setColumnsOpen] = useState(false);
  const [message, setMessage] = useState('');
  // Activity can name the same task id in different projects. Retain its project
  // through later snapshot updates, even when Home is shown under All projects.
  const [selection, setDetail] = useState<string | { key: string; project: string } | null>(() => zone === CENTRE ? requestedCard() : null);
  const detail = typeof selection === 'string' ? selection : selection?.key ?? null;
  const detailProject = typeof selection === 'string' ? null : selection?.project;
  useEffect(() => {
    if (zone !== CENTRE) return;
    const focus = () => {
      const wantProject = requestedBoardProject();
      const wantConv = requestedBoardConv();
      if (wantConv !== undefined) (clearBoardConv(), setLastLocal(wantConv));
      if (wantProject !== undefined) {
        clearBoardProject();
        setPrefs((p) => ({ ...p, project: wantProject }));
        setQuery('');
        setEditing(false);
        setRoadStart(null);
        setDetail(null);
        setMessage('');
        setAddingRoad(null);
        setRoadPanel(null);
        setPanelAll(false);
        setPanelProjectReq(null);
      }
      const key = requestedCard();
      if (key) {
        setDetail(key);
        clearRequest();
      }
    };
    focus();
    window.addEventListener(BOARD_OPEN, focus);
    return () => window.removeEventListener(BOARD_OPEN, focus);
  }, [zone]);
  const [cli, setCli] = useState(false);
  // C7b: the search query is this window's, not part of the saved view.
  const [query, setQuery] = useState('');
  // A refused or unanswered board_undo leaves Undo disabled for this window, saying why (a reload retries).
  const [undoOff, setUndoOff] = useState(false);
  const cliId = useId();
  // M2 BRD-3: manual card currently in in-place title rename, by key.
  const [renamingKey, setRenamingKey] = useState<string | null>(null);
  const root = useRef<HTMLElement>(null);
  const inside = useRef({ pointer: false, focus: false });
  const liveRef = useRef(live);
  liveRef.current = live;
  const shown = held ?? live;
  const [addingRoad, setAddingRoad] = useState<string | null>(null);
  const [roadPanel, setRoadPanel] = useState<'conv' | 'act' | null>(null);
  const [panelAll, setPanelAll] = useState(false);
  const [panelProjectReq, setPanelProjectReq] = useState<string | null>(null);
  const [lastLocal, setLastLocal] = useState<string | null>(null);
  const [pendingDecisions, setPendingDecisions] = useState<ReadonlyMap<string, DecisionDraft>>(() => new Map());
  const decisionGen = useRef(new Map<string, number>());
  const bumpDecision = useCallback((key: string) => {
    const next = (decisionGen.current.get(key) ?? 0) + 1;
    decisionGen.current.set(key, next);
    return next;
  }, []);
  const setPendingDecision = useCallback((key: string, next: DecisionDraft, expectedGen?: number) => {
    const current = decisionGen.current.get(key) ?? 0;
    if (expectedGen !== undefined && current !== expectedGen) {
      setPendingDecisions((old) => {
        const kept = old.get(key);
        return kept && !kept.error ? new Map(old).set(key, { draft: kept.draft, error: next.error }) : old;
      });
      return;
    }
    bumpDecision(key);
    setPendingDecisions((old) => new Map(old).set(key, next));
  }, [bumpDecision]);
  const clearPendingDecision = useCallback((key: string, expectedGen?: number) => {
    if (expectedGen !== undefined && expectedGen !== (decisionGen.current.get(key) ?? 0)) return;
    bumpDecision(key);
    setPendingDecisions((old) => {
      if (!old.has(key)) return old;
      const next = new Map(old);
      next.delete(key);
      return next;
    });
  }, [bumpDecision]);
  const addButton = useRef<HTMLButtonElement>(null);
  const convButton = useRef<HTMLButtonElement>(null);
  const actButton = useRef<HTMLButtonElement>(null);
  const viewRef = useRef<{ project: string | null; localProject: string | null; detail: string | null }>({ project: prefs.project, localProject: null, detail });

  useEffect(() => savePrefs(prefs), [prefs]);
  useEffect(() => saveView(viewZone, view), [viewZone, view]);
  useEffect(() => {
    if (live) setPrefs((p) => (remember(p.order, live) === p.order ? p : { ...p, order: remember(p.order, live) }));
  }, [live]);
  const request = useCallback(async (r: { op: string; [k: string]: unknown }) => ((await core.request(r)) as { board: Snapshot }).board, [core]);
  // Every snapshot load takes a sequence number; an answer applies only when no newer one was already applied.
  const snapSeq = useRef(0);
  const snapApplied = useRef(0);
  const commitSnap = useCallback((s: Snapshot, seq: number, hold = false) => {
    if (seq < snapApplied.current) return false;
    snapApplied.current = seq;
    setLive(s);
    if (!hold) setHeld((h) => (h ? s : null));
    return true;
  }, []);
  const apply = useCallback((s: Snapshot) => {
    commitSnap(s, ++snapSeq.current);
  }, [commitSnap]);
  const runSnap = useCallback(async (r: { op: string; [k: string]: unknown }, hold = false) => {
    const seq = ++snapSeq.current;
    const s = await request(r);
    if (!commitSnap(s, seq, hold) && r.op !== snapshotRequest.op) {
      // A poll can finish before a delayed write reply, leaving the held grid unchanged.
      // Read after the acknowledgement so neither the poll nor the old reply can roll back a later edit.
      const fresh = ++snapSeq.current;
      await request(snapshotRequest).then((next) => commitSnap(next, fresh), () => {});
    }
  }, [request, commitSnap]);
  const fetchSnapshot = useCallback((hold = false) => runSnap(snapshotRequest, hold), [runSnap]);
  const acts = useRef(0);
  const act = useCallback(
    async (r: { op: string; [k: string]: unknown }) => {
      const mine = ++acts.current;
      try {
        await runSnap(r);
        setMessage('');
      } catch (e) {
        const text = rawError(e);
        setMessage(lineError(t, e));
        // A refused write shows the board as it is now.
        if (mine === acts.current) await fetchSnapshot().catch(() => {});
        throw new Error(text);
      }
    },
    [runSnap, fetchSnapshot, t],
  );

  useEffect(() => {
    const tick = () => {
      // No request while the widget is hidden (another tab of its zone, a folded zone, a hidden window).
      if (document.visibilityState !== 'visible' || !root.current?.offsetParent) return;
      void fetchSnapshot(true).catch(() => {});
    };
    tick();
    const t = setInterval(tick, 1000);
    return () => clearInterval(t);
  }, [fetchSnapshot]);

  // board_seen is sent by useBoardSeen in App, so it works with no Board placed; the next poll shows it.

  const hold = () => setHeld((h) => h ?? liveRef.current);
  const release = () => {
    if (inside.current.focus && !root.current?.contains(document.activeElement)) inside.current.focus = false;
    if (!inside.current.pointer && !inside.current.focus) setHeld(null);
  };
  // pointerleave and blur are not sent when the hovered or focused element unmounts, so while held any pointer
  // move or focus outside the board reconciles both flags.
  useEffect(() => {
    if (!held) return;
    const syncFocus = () => {
      if (inside.current.focus && !root.current?.contains(document.activeElement)) inside.current.focus = false;
    };
    const move = (e: PointerEvent) => {
      syncFocus();
      if (root.current?.contains(e.target as Node)) return;
      inside.current.pointer = false;
      if (!inside.current.focus) setHeld(null);
    };
    const focus = () => (syncFocus(), !inside.current.pointer && !inside.current.focus && setHeld(null));
    window.addEventListener('pointermove', move);
    window.addEventListener('focusin', focus);
    return () => (window.removeEventListener('pointermove', move), window.removeEventListener('focusin', focus));
  }, [held]);
  // Held updates the user would see: new cards and cards that changed column or ready state, among those the filter shows.
  const fresh = held && live ? live.cards.filter((c) => {
    if (prefs.project !== null && c.project !== prefs.project) return false;
    const prev = held.cards.find((h) => keyOf(h) === keyOf(c));
    return prev?.column !== c.column || !!prev?.ready_now !== !!c.ready_now;
  }).length : 0;
  // An invalid board.toml is shown at once, held or not.
  const error = live?.error ?? null;

  // V2.5-37: the filter chips narrow the snapshot before it is arranged, so drops and keys count only what is shown.
  const tick = Math.floor(Date.now() / 1000) * 1000; // the poll re-renders each second
  // While held (needs 26) the chips judge the board as it was: the clock and session states freeze with it.
  const watching = view.mode === 'watch' && view.density !== 'list';
  const allRuns = useOpenRuns();
  const failedRuns = watching ? allRuns : NO_RUNS;
  const { machines: fleet } = useFleet();
  const frozen = useRef<{ now: number; sessions: Session[]; runs: string[]; machines: FleetMachine[] } | null>(null);
  if (!held) frozen.current = null;
  else frozen.current ??= { now: tick, sessions, runs: failedRuns.map((c) => c.id), machines: fleet };
  const now = frozen.current?.now ?? tick;
  const judged = frozen.current?.sessions ?? sessions;
  const machines = frozen.current?.machines ?? fleet;
  // First match wins, as `find` did; one pass per snapshot of sessions instead of a scan per card in each memo below.
  const judgedById = useMemo(() => judged.reduce((m, s) => (m.has(s.id) ? m : m.set(s.id, s)), new Map<string, Session>()), [judged]);
  const judgedOf = useCallback((c: Card) => (c.session_id == null ? undefined : judgedById.get(c.session_id)), [judgedById]);
  // A run that fails while the board is held waits; one that is answered leaves at once.
  const runs = useMemo(() => failedRuns.filter((c) => !frozen.current || frozen.current.runs.includes(c.id)), [failedRuns, held]);
  const settings = shown?.settings ?? SETTINGS;
  const threshold = settings.stale_minutes;
  const filtered = useMemo(() => {
    if (!shown) return null;
    const col = (c: Card) => shown.columns.find((x) => x.id === c.column) ?? shown.columns[0];
    const session = judgedOf;
    const all = withRuns(shown, runs, session);
    return { ...all, cards: all.cards.filter((c) => !gone(session(c)) && passes(c, view.filters, col(c), shown.columns, session(c), now, threshold) && matchesQuery(c, query)) };
  }, [shown, runs, view.filters, judgedOf, now, threshold, query]);
  const lists = useMemo(() => (filtered ? arrange(filtered, prefs.order, prefs.project) : new Map<string, Card[]>()), [filtered, prefs.order, prefs.project]);
  // A card whose column is gone is listed under the first column (arrange); the lanes place it there too.
  // The rail's badge counts the whole board; it reads this snapshot instead of polling beside the widget.
  // `narrowed` is judged on the live board (what the chips and search leave of it), not on a held one, so a hold alone never says "all boards".
  const liveShown = useMemo(() => {
    if (!live) return null;
    const col = (c: Card) => live.columns.find((x) => x.id === c.column) ?? live.columns[0];
    return withRuns(live, failedRuns, judgedOf).cards.filter((c) => (prefs.project === null || c.project === prefs.project) && !gone(judgedOf(c)) && passes(c, view.filters, col(c), live.columns, judgedOf(c), now, threshold) && matchesQuery(c, query));
  }, [live, failedRuns, prefs.project, view.filters, judgedOf, now, threshold, query]);
  useEffect(() => void (live && liveShown && shareBoard(withRuns(live, allRuns, judgedOf), liveShown)), [live, allRuns, liveShown]);
  const lanes = useMemo(() => laneList([...lists].flatMap(([col, cards]) => cards.map((c) => (c.column === col ? c : { ...c, column: col }))), view.lane), [lists, view.lane]);
  const roles = useMemo(() => [...new Set([...(live?.cards ?? []).flatMap((c) => (c.attachments ?? []).map((a) => a.role)), ...view.filters.role].filter(Boolean))].sort(), [live, view.filters.role]);

  // V2.5-69 (ticket 289): the watch view. Columns derive from state; a lane per project only when more than one project shows.
  const pinSet = useMemo(() => new Set(pins), [pins]);
  const projects = useMemo(() => orderProjects(roots, [...(live?.cards ?? []), ...failedRuns], prefs.project, pins, watching), [live, failedRuns, prefs.project, roots, pins, watching]);
  const nameOf = useProjectName(projects);
  const allView = watching && prefs.project === null;
  const localProjects = useMemo(() => projects.filter((p) => !roots || roots.includes(p)), [projects, roots]);
  // A project of a linked Mac has cards here, but this core does not hold its plan.
  const planProject = prefs.project && (!roots || roots.includes(prefs.project)) ? prefs.project : null;
  const project = watching ? planProject : null;
  viewRef.current = { project: prefs.project, localProject: project, detail };
  const [roadStart, setRoadStart] = useState<(RoadStart & { core: CoreClient; project: string }) | null>(null);
  const road = useRoad(core, planProject, root, !!held, roadStart?.core === core && roadStart.project === project ? roadStart : undefined);
  const roads = useRoads(core, localProjects, root, !!held, allView);
  useEffect(() => {
    if (roadStart && roadStart.core === core && roadStart.project === project) setRoadStart(null);
  }, [roadStart, core, project]);
  const openProject = (next: string | null, stage?: string) => {
    if (next !== prefs.project || stage !== undefined) (setDetail(null), setMessage(''), setAddingRoad(null), setRoadPanel(null), setPanelAll(false), setPanelProjectReq(null));
    setRoadStart(next ? { core, project: next, plan: roads.plans.get(next), error: roads.errors.get(next), stage } : null);
    setPrefs((p) => ({ ...p, project: next }));
  };
  const watchBuckets: Bucket[] = view.showIdle ? [...BUCKETS, 'idle'] : BUCKETS;
  const byState = useCallback((c: Card) => bucketOf(c, shown?.columns ?? [], judgedOf(c)), [shown, judgedOf]);
  const isFailed = useCallback((c: Card) => broken(c, judgedOf(c)) || c.result?.outcome === 'failed' || !!c.workers?.some((w) => w.state === 'failed'), [judgedOf]);
  const recent = useMemo(() => byRecent([...lists.values()].flat()), [lists]);
  const planned = useMemo(
    () => (project && road.stages.length && shown ? revealDeferred(roadCards(project, road.stages, road.stage, !!road.deferred, shown.cards, recent, byState, view.filters, query, isFailed), detail, !!road.deferred) : null),
    [project, road.stages, road.stage, road.deferred, shown, recent, byState, view.filters, query, detail, isFailed],
  );
  const allPlanned = useMemo(
    () => planAllProjects(allView, projects, roads.plans, roads.deferred, shown, recent, byState, view.filters, query, detail, isFailed),
    [allView, projects, roads.plans, roads.deferred, shown, recent, byState, view.filters, query, detail, isFailed],
  );
  // The stages of the other Macs: drawn beside this Mac's plans, never part of them.
  const peers = useMemo(() => (watching ? peerRoads(machines, roots, prefs.project, nameOf) : []), [watching, machines, roots, prefs.project, nameOf]);
  const peerDeferred = planned ? !!road.deferred : roads.deferred;
  const peerPlanned = useMemo(
    () => planAllProjects(peers.length > 0, peers.map((p) => p.id), new Map(peers.map((p) => [p.id, { stages: p.stages }])), peerDeferred, shown && { ...shown, cards: [] }, [], byState, view.filters, query, detail),
    [peers, peerDeferred, shown, byState, view.filters, query, detail],
  );
  const unread = machines.flatMap((m) => {
    const why = watching && m.roads?.old && !Object.keys(m.roads.projects).length && WHY[m.roads.old];
    return why ? [{ id: m.id, text: t(why, { mac: m.name }) }] : [];
  });
  const isRoad = !!planned || !!allPlanned;
  const localPlanned = useMemo(() => localProjects.filter((p) => (roads.plans.get(p)?.stages.length ?? 0) > 0), [localProjects, roads.plans]);
  const panelProject = planned && project ? project : allPlanned ? (lastLocal && localPlanned.includes(lastLocal) ? lastLocal : (localPlanned[0] ?? null)) : null;
  const team = useTeam(core, true);
  const digest = useDigest(allView);
  const cardlessAsks = useMemo(() => cardlessWaiting(sessions, ownerList, live?.cards ?? [], prefs.project), [sessions, ownerList, live, prefs.project]);
  const localSelected = prefs.project && (!roots || roots.includes(prefs.project) || (!!team.home && prefs.project === team.home)) ? prefs.project : null;
  const isRemoteProject = prefs.project !== null && !localSelected;
  const requestedConvProject = panelProjectReq && (!roots || roots.includes(panelProjectReq) || (!!team.home && panelProjectReq === team.home)) ? panelProjectReq : null;
  const led = (p: string) => hasLead(team, p);
  const coordFor = (p: string | null) => {
    const places = (p === null ? projects : [p]).filter(led);
    const leads = places
      .map((place) => coordinatorOf(team, sessions, place === team.home && !team.coordinators?.[place] ? '' : place))
      .filter((s): s is Session => !!s);
    return coordinator(sessions, p, places.length ? leads : undefined);
  };
  const coord = coordFor(prefs.project);
  const isLocalConv = (p: string | null) => !!p && (localProjects.includes(p) || (!!team.home && p === team.home));
  const defaultConvProject = prefs.project !== null
    ? localSelected
    : (isLocalConv(lastLocal) ? lastLocal : (panelProject ?? localProjects.find(led) ?? localProjects[0] ?? (led(team.home) ? team.home : null)));
  const convProject = roadPanel === 'conv' && requestedConvProject ? requestedConvProject : defaultConvProject;
  const actScope = prefs.project !== null ? localSelected : null;
  useEffect(() => {
    if (!lastDaily()) void fetchDaily(core).catch(() => {});
  }, [core]);
  const activityFresh = useSyncExternalStore(
    onDaily,
    () => {
      const d = lastDaily();
      return d && !isRemoteProject ? freshOf(d, undefined, actScope, team.home) : 0;
    },
  );
  const addRoad = addingRoad ? (planned && addingRoad === project ? road : allPlanned && localPlanned.includes(addingRoad) ? roads.placeFor(addingRoad) : null) : null;
  const addOpen = !!addRoad;
  const toggleRoadPanel = (next: 'conv' | 'act') => {
    setAddingRoad(null);
    setPanelAll(false);
    setRoadPanel((cur) => {
      const closing = cur === next;
      setPanelProjectReq(!closing && next === 'conv' ? defaultConvProject : null);
      return closing ? null : next;
    });
    roads.setNotice(undefined);
    road.update({ notice: undefined });
  };
  const addCard = () => (panelProject ? (setRoadPanel(null), setAddingRoad(addOpen ? null : panelProject)) : setEditor({ card: null, column: shown?.columns[0]?.id ?? '' }));
  useEffect(() => {
    if (localSelected) setLastLocal(localSelected);
  }, [localSelected]);
  const prevProject = useRef(prefs.project);
  useEffect(() => {
    setAddingRoad(null);
    if (prevProject.current !== prefs.project) {
      setRoadPanel(null);
      setPanelAll(false);
      setPanelProjectReq(null);
    }
    prevProject.current = prefs.project;
  }, [prefs.project, isRoad]);
  useEffect(() => {
    if (zone !== CENTRE) return;
    const applyPanel = () => {
      const req = takeBoardPanel();
      if (!req) return;
      setAddingRoad(null);
      // An explicit room command targets that project even after browsing a linked Mac.
      // Home has a room but no project filter. Activity keeps the saved filter.
      if (req.kind === 'conv' && req.project) {
        const target = req.project === team.home ? null : req.project;
        prevProject.current = target;
        setPrefs((p) => ({ ...p, project: target }));
        setDetail(null);
      }
      setPanelAll(req.kind === 'act' && req.project === null);
      setPanelProjectReq(req.kind === 'conv' ? (req.project ?? null) : null);
      setRoadPanel(req.kind);
    };
    applyPanel();
    window.addEventListener(BOARD_PANEL, applyPanel);
    return () => window.removeEventListener(BOARD_PANEL, applyPanel);
  }, [zone, team.home]);
  useEffect(() => {
    if (!addingRoad || addOpen) return;
    setAddingRoad(null);
    if (!document.activeElement || document.activeElement === document.body) addButton.current?.focus();
  }, [addingRoad, addOpen]);
  const noticeBusy = !!(detail || editing || editor || columnsOpen || addOpen || roadPanel);
  useEffect(() => {
    const hasNotice = (allView && !!roads.notice) || (!!project && !!road.notice);
    if (!hasNotice || noticeBusy) return;
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || composing(e) || e.defaultPrevented || isTypingTarget(e.target) || isTypingTarget(document.activeElement)) return;
      if (document.querySelector('[role="menu"], [role="alertdialog"], dialog[open]')) return;
      if ([...document.querySelectorAll('[role="dialog"]')].some((d) => !d.contains(root.current))) return;
      if (root.current?.querySelector('[data-road-dragging="true"]')) return;
      e.preventDefault();
      if (roads.notice) roads.setNotice(undefined);
      if (road.notice) road.update({ notice: undefined });
    };
    window.addEventListener('keydown', esc);
    return () => window.removeEventListener('keydown', esc);
  }, [allView, project, roads.notice, road.notice, noticeBusy]); // eslint-disable-line react-hooks/exhaustive-deps
  const room = useRoom(core, convProject, true, roadPanel === 'conv' && !!convProject && !isRemoteProject);
  const showConv = !isRemoteProject && !!convProject && (led(convProject) || room.messages.length > 0 || roadPanel === 'conv');
  const activePositions = planned?.positions ?? allPlanned?.positions;
  const watchSource = planned?.cards ?? allPlanned?.cards ?? recent;
  const placeOf = useCallback((c: Card) => activePositions?.get(c) ?? peerPlanned?.positions.get(c), [activePositions, peerPlanned]);
  const bucketFor = useCallback((c: Card) => placeOf(c)?.bucket ?? byState(c), [byState, placeOf]);
  const watchAll = useMemo(() => watchSource.filter((c) => watchBuckets.includes(bucketFor(c))), [watchSource, view.showIdle, bucketFor]); // eslint-disable-line react-hooks/exhaustive-deps
  const period = view.donePeriod ?? settings.done_days;
  // Ticket 1090: Done cards outside the period leave the Done bucket (cells and count) for its Archive fold, as in the columns view.
  const watchOld = useMemo(() => {
    const old = aged(period, now, shown?.columns ?? []);
    return new Set(watchAll.filter((c) => bucketFor(c) === 'done' && old(c)));
  }, [watchAll, bucketFor, period, now, shown]);
  const watchLanes = useMemo(
    () => withPeers(buildWatchLanes(watchAll.filter((c) => !watchOld.has(c)), shown?.cards ?? [], planned, allPlanned ?? (allView ? peerPlanned : null), projects, view.watchLanes, nameOf), peers, peerPlanned?.cards ?? []),
    [watchAll, watchOld, shown, planned, allPlanned, allView, peerPlanned, peers, projects, view.watchLanes, nameOf],
  );
  const watchCounts = useMemo(() => {
    const n = new Map<Bucket, number>();
    for (const lane of watchLanes) for (const c of lane.cards) n.set(bucketFor(c), (n.get(bucketFor(c)) ?? 0) + 1);
    return n;
  }, [watchLanes, bucketFor]);
  // Ticket 991 B16: an idle session not drawn is not missing work; the line under the grid says the rule and the count.
  const idleHidden = watching && !view.showIdle ? watchSource.filter((c) => bucketFor(c) === 'idle').length : 0;
  const itemIn = (project: string, id: string) => {
    const item = live?.cards.find((c) => c.source === 'item' && c.project === project && c.id === id);
    return item ? { key: keyOf(item), project } : null;
  };
  const detailCard = detail ? ([...(live?.cards ?? []), ...failedRuns].find((c) => keyOf(c) === detail && (detailProject == null || c.project === detailProject)) ?? null) : null;
  const { owner, ownerPlanned, placed, placeId, placeRoad, waiting } = findPlaced(detail, project, detailCard, planned, allPlanned, road, roads);
  // A conversion reply can remove the idea without naming a task for its draft.
  // Keep only the open editor mounted. The grid and actions use the returned plan.
  const [draftIdea, setDraftIdea] = useState<{ key: string; place: Placement } | null>(null);
  if (draftIdea && (draftIdea.key !== detail || placed)) setDraftIdea(null);
  const peerHit = detail && peerPlanned ? [...peerPlanned.positions].find(([c]) => keyOf(c) === detail) : undefined;
  const panelPlace = placed ?? (draftIdea?.key === detail ? draftIdea.place : peerHit?.[1]);
  useEffect(() => {
    const p = ownerPlanned ? owner : (detailCard?.project && localProjects.includes(detailCard.project) ? detailCard.project : null);
    if (p) setLastLocal(p);
  }, [ownerPlanned, owner, detailCard?.project, localProjects]);
  const retriedDetail = useRef<string | null>(null);
  const roadTask = detail?.match(/^integration:road:(?:(.*):)?(t\d+)@(\d+)$/);
  const roadTaskKey = roadTask ? keyOf({ source: 'item', id: roadTask[2] }) : null;
  const roadTaskProject = roadTask?.[1] ?? owner ?? project;
  const roadTaskCreated = roadTask ? Number(roadTask[3]) : null;
  const roadTaskLive = roadTaskKey
    ? live?.cards.find((c) => keyOf(c) === roadTaskKey && c.created === roadTaskCreated && (!roadTaskProject || c.project === roadTaskProject))
    : undefined;
  useEffect(() => {
    if (renamingKey && live && !live.cards.some((c) => keyOf(c) === renamingKey)) setRenamingKey(null);
    if (retriedDetail.current !== detail) retriedDetail.current = null;
    if (!detail) return;
    if (roadTaskLive) {
      // A poll may have found the task while its placeholder was held. Opening it is an explicit refresh.
      setHeld((h) => h && liveRef.current);
      setDetail(roadTaskKey!);
      return;
    }
    if (placed && !placed.live && roadTaskKey && retriedDetail.current !== detail) {
      retriedDetail.current = detail;
      void fetchSnapshot().catch(() => {});
    }
    if (live && !detailCard && !panelPlace) setDetail(null); // the card is gone (deleted, or its source ended)
  }, [detail, renamingKey, live, detailCard, placed, panelPlace, roadTaskKey, roadTaskLive, fetchSnapshot]);

  const wcols = useRef<HTMLDivElement>(null);
  const roadFor = useCallback(
    (p: string) => {
      if (planned && p === project) return { saving: road.saving, stages: road.stages, stage: road.stage, place: road.place, notify: (notice: string) => road.update({ notice, refused: undefined }) };
      if (allPlanned && allPlanned.progressByProject.has(p)) return roads.placeFor(p);
      return null;
    },
    [planned, project, road, allPlanned, roads],
  );
  const roadDrag = useRoadDrag({
    root,
    roadFor,
    project,
    cards: watchAll,
    positions: activePositions ?? null,
    bucketOf: bucketFor,
    isFailed,
    t,
  });
  const roadRel = useRoadRelations({
    root,
    positions: activePositions ?? null,
    cards: watchAll,
    bucketOf: bucketFor,
    detail,
    disabled: !isRoad || roadDrag.active,
  });

  const focusAfter = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (!focusAfter.current) return;
    const card = root.current?.querySelector<HTMLElement>(`[data-card="${CSS.escape(focusAfter.current)}"]`);
    (card?.matches('[tabindex="0"], button') ? card : card?.querySelector<HTMLElement>('[tabindex]'))?.focus(); // a Done card with facts focuses its inner button; a list row is a button
    focusAfter.current = null;
  });

  /**
   * Drag and keyboard both land here: a card dropped at `index` among the cards shown in `column`. The chips may hide
   * cards, so the drop is turned into its shown neighbours and placed in the unfiltered board: hidden cards keep their place.
   */
  const place = useCallback(
    (card: Card, column: string, index: number) => {
      if (!filtered || !shown) return;
      const key = keyOf(card);
      const { beforeTaskId, afterTaskId } = dropNeighborsForIndex((lists.get(column) ?? []).map(keyOf), key, index);
      setPrefs((p) => {
        const all = (arrange(shown, p.order, p.project).get(column) ?? []).map(keyOf).filter((k) => k !== key);
        // Right above the card it was dropped before (a hidden card between stays above): Alt+Up passes exactly one card.
        const at = afterTaskId !== null ? all.indexOf(afterTaskId) : beforeTaskId !== null ? all.indexOf(beforeTaskId) + 1 : all.length;
        return { ...p, order: placeCard(shown, p.order, p.project, key, column, at) };
      });
      if (column === card.column) return;
      apply(withColumn(shown, key, column));
      const targetCol = shown.columns.find((c) => c.id === column);
      const closingItem = card.source === 'item' && !!targetCol && isDone(targetCol);
      void act({ op: 'board_move', source: card.source, id: card.id, column }).then(
        () => {
          if (closingItem) {
            pushUndo({
              label: t('board.item.closedUndo', { title: card.title }),
              undo: async () => {
                await runSnap({ op: 'board_undo', id: card.id });
              },
            });
          }
        },
        () => {},
      );
    },
    [filtered, shown, lists, apply, act, runSnap, t],
  );
  const laneOf = useCallback((key: string) => lanes.find((l) => l.cards.some((c) => keyOf(c) === key))?.key ?? '', [lanes]);
  /**
   * A drop lands at `index` among one lane's cards in `column`; the order is column-wide, so it is the neighbour's place
   * there. A card's lane comes from its own fields, so a drop into another lane's row ends its own lane's cell.
   */
  const dropAt = useCallback(
    (card: Card, column: string, index: number, lane: string) => {
      const key = keyOf(card);
      const own = laneOf(key);
      if (lane !== own) index = Infinity;
      const all = (lists.get(column) ?? []).map(keyOf).filter((k) => k !== key);
      const cell = (lanes.find((l) => l.key === own)?.cards ?? []).filter((c) => c.column === column).map(keyOf).filter((k) => k !== key);
      const at = index < cell.length ? all.indexOf(cell[index]) : cell.length ? all.indexOf(cell[cell.length - 1]) + 1 : all.length;
      place(card, column, at);
    },
    [lists, lanes, laneOf, place],
  );
  const drag = useCardDrag(root, dropAt);

  const onKey = (e: React.KeyboardEvent, card: Card, column: Column) => {
    if (composing(e.nativeEvent) || isTypingTarget(e.target)) return;
    if (!e.altKey) {
      if (!e.metaKey && !e.ctrlKey && (e.code === 'Enter' || e.code === 'Space') && actionable(card)) (e.preventDefault(), open(card));
      return;
    }
    const by = { ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] }[e.code];
    if (!by || !movable(card)) return;
    e.preventDefault();
    e.stopPropagation();
    moveBy(card, column, by[0], by[1]);
  };
  /** Alt+arrows, ⌘[/⌘] and the card menu's next/prev: a column sideways keeps the card's row, up and down pass one neighbour. */
  const moveBy = (card: Card, column: Column, dx: number, dy: number) => {
    const cols = shown!.columns;
    const ci = cols.findIndex((c) => c.id === column.id);
    const to = cols[ci + dx];
    if (!to) return;
    // Within the card's own lane cell: up and down step past its neighbours there, left and right keep its row.
    const key = keyOf(card);
    const lane = laneOf(key);
    const cell = (lanes.find((l) => l.key === lane)?.cards ?? []).filter((c) => c.column === column.id).map(keyOf);
    const i = cell.indexOf(key);
    const index = i + dy;
    if (dy && (index < 0 || index >= cell.length)) return;
    focusAfter.current = key;
    dropAt(card, to.id, Math.max(0, index), lane); // a card with open details may be hidden by a filter: no row to keep
  };
  /** M2 BRD-3 (⌘↩): move a movable card straight into the Done column, preserving focus on it. */
  const moveToDone = (card: Card) => {
    const doneCol = shown?.columns.find(isDone);
    if (!doneCol || !movable(card) || card.column === doneCol.id) return;
    const key = keyOf(card);
    focusAfter.current = key;
    dropAt(card, doneCol.id, 0, laneOf(key));
  };
  const closeDetail = useCallback(() => {
    focusAfter.current = detail;
    setDetail(null);
  }, [detail]);
  /** A card shows its details in every view; "Open session" in them jumps. Only a card that is just a link opens that link. */
  const open = (card: Card) => {
    if (!watching && !card.session_id && link(card)) return void openLink(link(card)!);
    if (!watching && !actionable(card)) return;
    setEditing(false);
    setDetail(keyOf(card));
  };
  const onCardClick = (e: React.MouseEvent, card: Card) => {
    if (drag.consumeClick()) return;
    const key = keyOf(card);
    if (renamingKey === key) return;
    // M2 BRD-3: clicking the title of an already-selected manual card enters inline rename.
    if (card.source === 'manual' && detail === key && (e.target as HTMLElement | null)?.closest('.btt')) {
      setRenamingKey(key);
      return;
    }
    setRenamingKey(null);
    open(card);
  };

  // needs 171 (r7): the card menu. A key is looked up among the shown cards and must still be in the live board (one
  // deleted meanwhile does nothing); `can` decides what the menu greys and what the event may run.
  const prs = useRef(new Map<string, string>());
  const setPr = useCallback((key: string, url: string | null) => void (url ? prs.current.set(key, url) : prs.current.delete(key)), []);
  const find = (key: string) => {
    const card = lanes.flatMap((l) => l.cards).find((c) => keyOf(c) === key);
    return card && liveRef.current?.cards.some((c) => keyOf(c) === key) ? card : null;
  };
  const can = (card: Card, op: CardOp) => {
    const cols = shown?.columns ?? [];
    const ci = cols.findIndex((c) => c.id === card.column);
    if (op === 'open') return watching || actionable(card);
    if (op === 'edit' || op === 'delete') return card.source === 'manual';
    if (op === 'pr') return !!webUrl(prs.current.get(keyOf(card)));
    return movable(card) && ci >= 0 && !!cols[ci + (op === 'next' ? 1 : -1)];
  };
  const runOp = (card: Card, op: CardOp) => {
    const column = shown!.columns.find((c) => c.id === card.column)!;
    if (op === 'open') open(card);
    else if (op === 'edit') setEditor({ card, column: card.column });
    else if (op === 'pr') void openExternal(webUrl(prs.current.get(keyOf(card)))!);
    else if (op === 'delete') void remove(card).catch(() => {});
    else ((focusAfter.current = keyOf(card)), moveBy(card, column, op === 'next' ? 1 : -1, 0));
  };
  const menu = useRef({ find, can, runOp });
  menu.current = { find, can, runOp };
  useEffect(() => {
    const off = registerBoard((key, op) => {
      const card = menu.current.find(key);
      return !!card && menu.current.can(card, op);
    });
    const onCard = (e: Event) => {
      const { op, key } = (e as CustomEvent<CardEvent>).detail ?? {};
      const card = typeof key === 'string' ? menu.current.find(key) : null;
      if (!card) return; // another placed Board may hold it; a stale key does nothing
      e.stopImmediatePropagation(); // one Board acts
      if (menu.current.can(card, op)) menu.current.runOp(card, op);
    };
    window.addEventListener(CARD_EVENT, onCard);
    return () => (off(), window.removeEventListener(CARD_EVENT, onCard));
  }, []);

  const onShortcut = (shortcut: BoardShortcut): boolean => {
    if (document.visibilityState !== 'visible' || !root.current?.offsetParent || !shown) return false;
    if (editor || columnsOpen || document.querySelector('[role="menu"]')) return false;
    const active = document.activeElement as HTMLElement | null;
    const dlg = active?.closest('[role="dialog"], [role="alertdialog"]');
    if (dlg && !dlg.contains(root.current)) return false;
    const inBoard = !!active && root.current.contains(active);
    if (!inBoard) return false;
    const focusedKey = active.closest<HTMLElement>('[data-card]')?.getAttribute('data-card') ?? null;
    const targetKey = focusedKey ?? detail;
    const card = targetKey ? (find(targetKey) ?? (detailCard && keyOf(detailCard) === targetKey ? detailCard : null)) : null;
    if (!card) return false;
    if (shortcut.kind === 'rename') {
      // Details that cover the cards (a list, a bar, maximised): the title to edit is theirs, the card's own is hidden.
      const title = keyOf(card) === detail && root.current.querySelector<HTMLElement>('.wdetail[data-max] .wd-title-btn');
      if (title) return (title.click(), true);
      if (card.source !== 'manual' || view.density === 'list' || watching) return false;
      setRenamingKey(keyOf(card));
      return true;
    }
    if (watching || !movable(card)) return false;
    if (shortcut.kind === 'done') {
      moveToDone(card);
      return true;
    }
    const col = shown.columns.find((c) => c.id === card.column) ?? shown.columns[0];
    if (col) moveBy(card, col, shortcut.dx, 0);
    return true;
  };
  const shortcutRef = useRef(onShortcut);
  shortcutRef.current = onShortcut;
  useEffect(() => registerBoardShortcuts((s) => shortcutRef.current(s)), []);

  const save = (card: Card | null) => (d: CardDraft) => act({ op: 'board_put', id: card?.id ?? null, ...d });
  const renameCard = useCallback((card: Card, title: string) => act({ op: 'board_put', id: card.id, title, note: card.note, column: card.column, session_id: card.session_id }), [act]);
  const undoCard = useCallback(
    (card: Card) => {
      const sent = act({ op: 'board_undo', id: card.id });
      // A reply that comes after the 3 s below and says yes turns Undo back on; a refusal leaves it off with its reason.
      sent.then(() => setUndoOff(false), () => {});
      // Every frame with an id gets a reply since f268e65b; a reply the core still holds (or a lost socket) must not
      // leave Undo live, so no answer in 3 s counts as refused too.
      return Promise.race([sent, new Promise<void>((_, no) => setTimeout(() => no(new Error('no reply')), 3000))]).catch(() => setUndoOff(true));
    },
    [act],
  );
  /** V2-6a: deleting runs at once; Undo (Q9 ko-J12-1: core `board_undo` on the deleted id) restores the card whole, at its old place in the order. */
  const remove = async (card: Card) => {
    const key = keyOf(card);
    const at = prefs.order.indexOf(key);
    await act({ op: 'board_delete', id: card.id });
    pushUndo({
      label: t('board.deletedCard', { title: card.title }),
      undo: async () => {
        await runSnap({ op: 'board_undo', id: card.id });
        if (at >= 0) setPrefs((p) => ({ ...p, order: p.order.filter((k) => k !== key).toSpliced(Math.min(at, p.order.length), 0, key) }));
      },
    });
  };
  const putColumns = (columns: Column[]) => act({ op: 'board_columns_put', revision: shown?.revision ?? '', columns });
  // V2.5-38: board.toml `[settings]`, same revision rule as the columns.
  const putSettings = async (next: BoardSettings) => {
    await act({ op: 'board_settings_put', revision: shown?.revision ?? '', ...next });
    // New days chosen for the board count here too: they end this window's own period.
    if (next.done_days !== settings.done_days) setView((v) => ({ ...v, donePeriod: null }));
  };
  const ctx: CardCtx = {
    columns: shown?.columns ?? [],
    cards: live?.cards ?? [],
    now,
    sessions: new Map(sessions.map((s) => [s.id, s])),
    openSession: onOpen,
    setPr,
    coordinator: coord?.session.id ?? null,
    fields: view.fields,
    threshold,
  };
  // Ticket 1066: done cards outside the period leave the Done column (counts and cells) but stay in the lanes' "n/m done".
  const archived = archivedIn(shown?.columns ?? [], period, now);
  const donePeriod = <DonePeriod t={t} value={period} now={now} onChange={(next) => setView((v) => ({ ...v, donePeriod: next }))} />;
  const outside = typeof period === 'object';
  const counts = new Map([...lists].map(([id, cards]) => [id, cards.filter((c) => !archived(c)).length]));
  // Ticket 407: the header counts the cards the columns draw (the watch view leaves Idle out unless asked), from the same list.
  const drawn = watching ? watchLanes.reduce((n, l) => n + l.cards.length, 0) : [...lists.values()].reduce((n, cards) => n + cards.filter((c) => !archived(c)).length, 0);
  // V2.5-38: the pencil opens the edit panel (draft B); the panel sits beside the board, or over a narrow list.
  const pencil = (
    <button
      type="button"
      className="bpen"
      aria-label={t('board.edit.open')}
      title={t('board.edit.open')}
      aria-pressed={editing}
      disabled={!shown}
      onClick={() => {
        const next = !editing;
        if (next) setDetail(null);
        setEditing(next);
      }}
    >
      <Pencil />
    </button>
  );
  const panel = editing && shown && <EditPanel t={t} columns={shown.columns} onPut={putColumns} view={view} onView={setView} roles={roles} settings={settings} onSettings={putSettings} onClose={() => setEditing(false)} />;

  // A list row and a bar's sidebar have no room beside the cards: the details take their place there.
  const narrow = view.density === 'list' || BAR_SIDES.includes(viewZone);
  /** A press on the name of another card: its detail opens, and the grid shows it when it is drawn. */
  const jump = (key: string) => {
    setDetail(key);
    requestAnimationFrame(() => root.current?.querySelector(`[data-card="${CSS.escape(key)}"]`)?.scrollIntoView({ block: 'nearest' }));
  };
  const detailFailed = !!detailCard && isFailed(detailCard);
  const placeProps = placeRoad && placeId
    ? {
        t,
        road: placeRoad,
        id: placeId,
        title: detailCard?.title ?? placed!.entry.card.title,
        place: placed,
        waiting,
        failed: detailFailed,
        onGone: () => {
          const card = root.current?.querySelector<HTMLElement>(`:is(.wcard, .road-open)[data-card="${CSS.escape(detail!)}"]`);
          (card ?? root.current?.querySelector<HTMLElement>('.wdetail'))?.focus();
        },
      }
    : null;
  const placing = placeProps && <PlaceButtons key={detail ?? placeProps.id} {...placeProps} />;
  const refresh = () => fetchSnapshot();
  // The focused Board normally holds a snapshot still. Handing a folder over or
  // taking it back changes the ledger and the Board in the same user action.
  const worktrees = wt && {
    ...wt,
    team: async (path: string, lead: string) => {
      const result = await wt.team(path, lead);
      tasksChanged();
      void refresh().catch((e: unknown) => setMessage(rawError(e)));
      return result;
    },
  };
  const orderOf = placed ?? peerHit?.[1];
  const order = orderOf && <Order t={t} place={orderOf} title={detailCard?.title ?? orderOf.entry.card.title} onJump={jump} withParts={!orderOf.live} />;
  const decideIdea = ownerPlanned && owner && placed?.entry.state === 'idea'
    ? async (text: string) => {
        const startProject = prefs.project;
        const startDetail = detail;
        const ideaTitle = placed.entry.card.title;
        const after = async (task: string, noteError?: unknown) => {
          const nextKey = keyOf({ source: 'item', id: task });
          const stillHere = () => viewRef.current.project === startProject && viewRef.current.detail === startDetail;
          const notifyUnsaved = () => {
            const notice = t('board.road.decisionUnsaved', { title: ideaTitle });
            if (viewRef.current.project === null) roads.setNotice(notice);
            else if (viewRef.current.localProject) road.update({ notice });
            else setMessage(notice);
          };
          let noticed = false;
          if (noteError !== undefined) {
            setPendingDecision(nextKey, { draft: text, error: lineError(t, noteError) });
            if (!stillHere()) (noticed = true, notifyUnsaved());
          } else {
            clearPendingDecision(nextKey);
          }
          try {
            await refresh();
          } catch (e) {
            if (noteError !== undefined && !noticed) notifyUnsaved();
            throw e;
          }
          if (stillHere()) setDetail(nextKey);
          else if (noteError !== undefined && !noticed) notifyUnsaved();
        };
        if (planned) await road.convert(placed.entry.card.id, text, after);
        else await roads.convert(owner, placed.entry.card.id, text, after, () => {
          if (startDetail && viewRef.current.detail === startDetail) setDraftIdea({ key: startDetail, place: placed });
        });
      }
    : undefined;
  const details = panelPlace && !panelPlace.live ? (
    <PlanDetail
      key={detail ?? panelPlace.entry.card.id}
      t={t}
      place={panelPlace}
      order={order}
      now={now}
      onClose={closeDetail}
      onDecide={decideIdea}
      mac={peers.find((p) => p.id === peerHit?.[0].project)?.machine.name}
    >
      {placing}
    </PlanDetail>
  ) : detailCard && shown && !editing && (
    <WatchDetail
      leadSession={(detailCard.project === prefs.project ? coord : coordFor(detailCard.project ?? null))?.session.id}
      placing={placing}
      order={order}
      roadmap={!!planned || ownerPlanned}
      remote={
        (() => {
          if (core.scopeMachine) return true;
          // The ledger belongs to this Mac even when a seat works elsewhere.
          if (detailCard.source === 'item') return false;
          const s = sessions.find((x) => x.id === detailCard.session_id);
          if (s?.machine && (detailCard.source === 'session' || !s.joined)) return true;
          if (detailCard.attachments?.some((a) => { const x = sessions.find((y) => y.id === a.session_id); return !!x?.machine && !x.joined; })) return true;
          return !!detailCard.project && !!roots && !roots.includes(detailCard.project) && !(team.home && detailCard.project === team.home);
        })()
      }
      place={placed}
      bucketOf={bucketFor}
      onJump={jump}
      onRefresh={refresh}
      initialDecision={pendingDecisions.get(keyOf(detailCard))}
      decisionRev={decisionGen.current.get(keyOf(detailCard)) ?? 0}
      onDecisionChange={(next, sentRev) => setPendingDecision(keyOf(detailCard), next, sentRev)}
      onDecisionClear={(sentRev) => clearPendingDecision(keyOf(detailCard), sentRev)}
      key={keyOf(detailCard)}
      t={t}
      core={core}
      narrow={narrow}
      card={detailCard}
      cards={live?.cards ?? []}
      owner={ownerList}
      session={sessions.find((s) => s.id === detailCard.session_id)}
      sessions={ctx.sessions}
      bucket={bucketFor(detailCard)}
      column={watching ? undefined : shown.columns.find((c) => c.id === detailCard.column)}
      columns={shown.columns}
      now={now}
      undoOff={undoOff}
      onUndo={undoCard}
      onRename={detailCard.source === 'manual' ? (c, next) => renameCard(c, next).catch(() => {}) : undefined}
      onClose={closeDetail}
      onOpenSession={onOpen}
      term={term}
      decide={decide}
      wt={wt}
      onItem={id => {
        const item = detailCard.project && itemIn(detailCard.project, id);
        if (item) setDetail(item);
      }}
      onEdit={detailCard.source === 'manual' ? () => setEditor({ card: detailCard, column: detailCard.column }) : undefined}
    />
  );

  const handlers = {
    onPointerEnter: () => ((inside.current.pointer = true), hold()),
    onPointerLeave: () => ((inside.current.pointer = false), release()),
    onFocus: () => ((inside.current.focus = true), hold()),
    onBlur: (e: React.FocusEvent) => {
      if (e.currentTarget.contains(e.relatedTarget as Node)) return;
      // A moved card loses focus while it is re-mounted and gets it back in the same commit; look after that.
      setTimeout(() => {
        if (root.current?.contains(document.activeElement)) return;
        inside.current.focus = false;
        release();
      }, 0);
    },
  };
  const roadPanelView = !isRemoteProject && roadPanel && (roadPanel === 'act' || convProject) ? (
    <RoadPanels
      t={t}
      core={core}
      project={roadPanel === 'conv' ? convProject : (panelAll || prefs.project === null ? null : localSelected)}
      projectLabel={roadPanel === 'conv' && convProject && (prefs.project === null || requestedConvProject) ? (team.home && convProject === team.home ? t('lead.home') : nameOf(convProject)) : undefined}
      kind={roadPanel}
      sessions={sessions}
      room={room}
      log={roadPanel === 'act'
        ? (panelAll || prefs.project === null
            ? localPlanned.flatMap((p) => roads.logOf(p)).sort((a, b) => b.at - a.at)
            : (planned ? road.log : []))
        : []}
      now={now}
      wt={worktrees}
      onOpen={onOpen}
      openDecisions={decide ? (id) => decide(id ?? '') : undefined}
      onOpenProject={(p, task) => {
        const target = team.home && p === team.home ? null : p;
        openProject(target);
        setRoadPanel(null);
        setPanelAll(false);
        setPanelProjectReq(null);
        setDetail(task ? itemIn(p, task) : null);
      }}
      onClose={() => {
        const btn = roadPanel === 'conv' ? convButton.current : actButton.current;
        setRoadPanel(null);
        setPanelAll(false);
        setPanelProjectReq(null);
        btn?.focus();
      }}
    />
  ) : null;
  if (view.density === 'list') {
    // Draft B's right-bar widget: a one-line header (Board, the active filters, the pencil), the list, the saved view.
    const on = [view.filters.you && t('board.filter.you'), view.filters.role.length > 0 && t('board.filter.roleIs', { role: view.filters.role.join(', ') }), view.filters.stale && t('board.filter.stale'), view.filters.missing && t('board.filter.missing'), view.filters.hideIdle && t('board.filter.hideIdle')].filter((x): x is string => !!x);
    return (
      <section ref={root} className="board bnarrow" aria-label={t('board.region')} data-held={held ? 'true' : 'false'} data-zone={viewZone} {...handlers}>
        <div className="ph bhead">
          {/* In a bar's sidebar the sidebar header already names the Board: one title, as in draft B. */}
          {!BAR_SIDES.includes(viewZone) && (
            <>
              <svg className="bglyph" viewBox="0 0 24 24" aria-hidden>
                <g fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round"><rect x="3" y="4" width="18" height="16" rx="2" /><path d="M9 4v16M15 4v16M5.5 8h1.5M11 8h2M17 8h1.5M11 12h2" /></g>
              </svg>
              <span className="bsummary">{t('board.region')}</span>
            </>
          )}
          {on.map((x) => (
            <span key={x} className="bfc" data-on>
              {x}
            </span>
          ))}
          <SearchField t={t} value={query} onChange={setQuery} />
          <span className="bmsg" role="alert" title={error ?? message}>
            {error ? t('board.keptLast', { error: lineError(t, error) }) : message}
          </span>
          {roadPanel && (
            <button ref={roadPanel === 'conv' ? convButton : actButton} type="button" className="btn road-tool" aria-expanded onClick={() => toggleRoadPanel(roadPanel)}>
              {roadPanel === 'conv' ? t('board.road.conv') : t('board.road.act')}
            </button>
          )}
          {pencil}
        </div>
        {roadPanelView || panel || (shown && <ListView t={t} columns={shown.columns} lanes={lanes.map((l) => ({ ...l, cards: l.cards.filter((c) => !archived(c)) }))} old={lanes.flatMap((l) => l.cards).filter(archived)} now={now} sessions={sessions} onOpen={open} onKey={onKey} period={donePeriod} outside={outside} />)}
        {details}
        <div className="bepfoot">{t('board.view.saved', { view: [...on, t('board.density.list'), view.lane === 'none' ? t('board.view.noLanes') : t('board.view.lanes', { key: t(`board.lane.by.${view.lane}`) })].join(' · ') })}</div>
        {editor && shown && <CardEditor t={t} card={editor.card} columns={shown.columns} column={editor.column} sessions={sessions} onSave={save(editor.card)} onDelete={() => remove(editor.card!)} onClose={() => setEditor(null)} />}
      </section>
    );
  }
  return (
    <section
      ref={root}
      className="board"
      aria-label={t('board.region')}
      data-held={held ? 'true' : 'false'}
      data-zone={viewZone}
      data-mode={watching ? MODES[0] : MODES[1]}
      data-road={planned ? (road.expanded ? 'expanded' : 'small') : allPlanned ? ROAD_LANES : undefined}
      {...handlers}
    >
      <div className="ph bhead">
        <span className="bsummary">{t('board.region')} <span className="dim">· {cardCount(t, drawn)}</span></span>
        <SearchField t={t} value={query} onChange={setQuery} />
        <ProjectSelect t={t} projects={projects} pins={pinSet} labelOf={nameOf} value={prefs.project} onChange={(p) => openProject(p)} />
        <span className="bnew" role="status">
          {fresh > 0 ? t('board.fresh', { n: fresh }) : ''}
        </span>
        <span className="bmsg" role="alert" title={error ?? (message || (allView && roads.refused ? lineError(t, roads.refused) : ''))}>
          {error ? t('board.keptLast', { error: lineError(t, error) }) : message || (allView && roads.refused ? lineError(t, roads.refused) : '')}
        </span>
        {!watching && <ColourKey t={t} />}
        {!watching && coord && <Coordinator t={t} coord={coord} open={cli} onToggle={() => setCli(!cli)} cli={cliId} onOpen={onOpen} />}
        {(isRoad || peerPlanned) && (() => {
          const postponed = (planned ?? allPlanned)?.postponed ?? 0;
          const all = postponed + (peerPlanned?.postponed ?? 0);
          const pressed = all > 0 && peerDeferred;
          return (
            <button
              type="button"
              className="btn road-deferred"
              data-road-drop={roadDrag.canDefer && roadDrag.target?.kind === 'defer' ? DROP_CELL : undefined}
              aria-disabled={all === 0 || undefined}
              aria-pressed={pressed}
              onClick={() => {
                if (!all) return;
                if (planned) road.update({ deferred: !road.deferred, notice: undefined });
                else (roads.setDeferred((v) => !v), roads.setNotice(undefined));
              }}
            >
              {t('board.road.deferred')} {all}
            </button>
          );
        })()}
        {decide && cardlessAsks.length > 0 && (
          <button type="button" className="btn road-tool board-asks" data-board-asks onClick={() => decide(cardlessAsks[0].id)}>
            {t('lead.tasks.needs', { n: cardlessAsks.length })}
          </button>
        )}
        {showConv && (
          <button ref={convButton} type="button" className="btn road-tool" aria-expanded={roadPanel === 'conv'} onClick={() => toggleRoadPanel('conv')}>
            {room.unread > 0 ? `${t('board.road.conv')} ${room.unread}` : t('board.road.conv')}
          </button>
        )}
        {!isRemoteProject && (
          <button ref={actButton} type="button" className="btn road-tool" aria-expanded={roadPanel === 'act'} onClick={() => toggleRoadPanel('act')}>
            {activityFresh > 0 ? `${t('board.road.act')} ${activityFresh}` : t('board.road.act')}
          </button>
        )}
        <button ref={addButton} className="btn badd-primary" aria-expanded={panelProject ? addOpen : undefined} onClick={addCard} disabled={!shown}>
          {t('board.addCard')}
        </button>
        {!watching && (
          <button className="btn" onClick={() => setColumnsOpen(true)} disabled={!shown}>
            {t('board.columns')}
          </button>
        )}
        {!watching && road.stages.length > 0 && (
          <button type="button" className="btn road-tool" onClick={() => (setDetail(null), setRoadStart(null), setView({ ...view, mode: 'watch' }))}>
            {t('board.road.planInView', { view: t('board.watch.opt.watch') })}
          </button>
        )}
        <ViewOptions t={t} mode={view.mode} lanes={view.watchLanes} showIdle={view.showIdle} filters={view.filters} hideLanes={isRoad || !!peerPlanned} onMode={(mode) => (setDetail(null), setRoadStart(null), setView({ ...view, mode }))} onLanes={(watchLanes) => setView({ ...view, watchLanes })} onIdle={(showIdle) => setView({ ...view, showIdle })} onFilters={(filters) => setView({ ...view, filters })} />
        {!watching && pencil}
      </div>
      {addingRoad && addRoad && (() => {
        const addScope = prefs.project;
        return (
          <RoadAddCard
            t={t}
            project={addingRoad}
            projectLabel={nameOf(addingRoad)}
            projects={allPlanned ? localPlanned.map((p) => ({ path: p, name: nameOf(p) })) : undefined}
            allView={!!allPlanned}
            scopeKey={`${prefs.project ?? ''}\0${detail ?? ''}`}
            road={addRoad}
            onProjectChange={allPlanned ? (p) => (setAddingRoad(p), setLastLocal(p)) : undefined}
            onAdded={(key) => {
              if (!key) void refresh().catch(() => {});
              else if (viewRef.current.project === addScope) setDetail(key);
            }}
            onClose={() => {
              setAddingRoad(null);
              if (viewRef.current.project === addScope) addButton.current?.focus();
            }}
          />
        );
      })()}
      {roadPanelView}
      {project && (
        <ProjectRoad
          t={t}
          project={project}
          road={road}
          progress={planned?.progress}
          related={planned?.related}
          dropStage={roadDrag.target?.kind === 'stage' && roadDrag.target.project === project ? roadDrag.target.stage : undefined}
          relStages={roadRel.stages}
        />
      )}
      {localSelected && <ProjectLeadStrip t={t} core={core} project={localSelected} sessions={sessions} owner={ownerList} wt={worktrees} onOpenSession={onOpen} />}
      {watching && project && shown && <ProjectWayCard t={t} core={core} project={project} sessions={sessions} hasCards={watchAll.some((c) => c.source !== 'session') || !!query} />}
      {allView && <AllProjectsLeadRows t={t} core={core} projects={localProjects} laned={new Set(watchLanes.filter(isProjectLane).map((l) => l.key.slice(2)))} digest={digest} sessions={sessions} wt={worktrees} nameOf={nameOf} onOpenProject={openProject} onOpenSession={onOpen} />}
      {allView && roads.notice && <p className="road-notice" role="status">{roads.notice}</p>}
      {unread.map(({ id, text }) => <p key={id} className="road-notice" role="status">{text}</p>)}
      {!isRoad && <MissionStrip t={t} cards={[...lists.values()].flat()} all={shown?.cards ?? []} select={setDetail} />}
      {!watching && coord && cli && <CliLine t={t} id={cliId} />}
      {!watching && <Strip t={t} first={shown?.columns[0] ? columnTitle(t, shown.columns[0]) : ''} threshold={threshold} lane={view.lane} filters={view.filters} roles={roles} onLane={(lane) => setView({ ...view, lane })} onFilters={(filters) => setView({ ...view, filters })} onAddCard={addCard} />}
      <div className="bsplit">
      {watching && shown && (
        <WatchGrid
          t={t}
          columns={shown.columns}
          buckets={watchBuckets}
          lanes={watchLanes}
          counts={watchCounts}
          bucketOf={bucketFor}
          old={[...watchOld]}
          period={donePeriod}
          outside={outside}
          now={now}
          laneHead={allView || peers.length ? (lane, open, fold) => (isProjectLane(lane) || peers.some((p) => p.lane === lane.key) ? <ProjectLaneHead t={t} core={core} lane={lane} peer={peers.find((p) => p.lane === lane.key)} peerProgress={peerPlanned?.progressByProject} open={open} roots={roots} pins={pinSet} roads={roads} allPlanned={allPlanned} leadState={digest?.projects.find((r) => r.project === lane.key.slice(2))?.lead_state} sessions={sessions} wt={worktrees} relStages={roadRel.project === lane.key.slice(2) ? roadRel.stages : undefined} dropStage={roadDrag.target?.kind === 'stage' && roadDrag.target.project === lane.key.slice(2) ? roadDrag.target.stage : undefined} onFold={fold} onOpenProject={openProject} onOpenSession={onOpen} /> : null) : undefined}
          gridRef={wcols}
          dragging={roadDrag.active}
          relDim={roadRel.dim}
          relOf={isRoad ? (roadRel.relOf as (key: string) => 'self' | 'peer' | undefined) : undefined}
          nextDrop={roadDrag.target?.kind === 'end' ? (planned ? true : `p:${roadDrag.target.project}`) : false}
          nextFooter={
            planned && roadDrag.canDefer && (
              <div className="road-drop-defer" data-road-drop={roadDrag.target?.kind === 'defer' ? DROP_CELL : undefined} aria-hidden="true">
                {t('board.road.deferred')}
              </div>
            )
          }
          onPointerDown={isRoad ? roadDrag.onPointerDown : undefined}
          onPointerOver={isRoad ? roadRel.onPointerOver : undefined}
          onPointerLeave={isRoad ? roadRel.onPointerLeave : undefined}
          onFocus={isRoad ? roadRel.onFocus : undefined}
          onBlur={isRoad ? roadRel.onBlur : undefined}
          cell={(card, bucket) => {
            const place = placeOf(card);
            const cardRoad = !!planned || (!!card.project && !!allPlanned?.progressByProject.has(card.project));
            const peer = !!place && !activePositions?.has(card); // of another Mac: no drag, and this Mac's stage filter is not for it
            const plain = planned ? !!road.plain : roads.plain;
            const session = sessions.find((s) => s.id === card.session_id);
            const own = (!place || place.live) && (
              <WatchCard
                t={t}
                core={core}
                card={card}
                session={session}
                bucket={bucket}
                open={detail === keyOf(card)}
                ctx={ctx}
                road={cardRoad}
                hideWaits={place ? shownWaits(place) : undefined}
                showProject={!allPlanned && (view.watchLanes === 'none' || watchLanes.length < 2 || watchLanes[0]?.kind === 'all')}
                showMockup={cardRoad}
                onOpen={() => open(card)}
                onKeyDown={(e) => {
                  if (composing(e.nativeEvent) || e.altKey || e.metaKey || e.ctrlKey) return;
                  if (e.code === 'Enter' || e.code === 'Space') (e.preventDefault(), open(card));
                }}
              />
            );
            const drop = place && roadDrag.target?.kind === 'order' && roadDrag.target.project === card.project && roadDrag.target.anchor === place.entry.card.id ? roadDrag.target.side : undefined;
            return place ? (
              <RoadCard
                t={t}
                place={place}
                showStage={planned && !peer ? !road.stage : true}
                id={keyOf(card)}
                open={detail === keyOf(card)}
                draggable={!peer && (!!planned || cardRoad) && place.bucket !== 'done'}
                dragging={roadDrag.draggingId === place.entry.card.id && roadDrag.draggingProject === card.project}
                drop={drop}
                onOpen={() => setDetail(keyOf(card))}
                onJump={plain ? undefined : jump}
              >
                {own}
              </RoadCard>
            ) : (
              own
            );
          }}
        />
      )}
      {watching && isRoad && (
        <RoadLines
          gridRef={wcols}
          edges={roadRel.edges}
          layoutKey={`${road.stage?.name ?? ''}:${road.expanded ? 1 : 0}:${road.deferred ? 1 : 0}:${roads.deferred ? 1 : 0}:${detail ?? ''}:${watchAll.length}`}
        />
      )}
      {!watching && shown && (
        <LaneGrid
          t={t}
          columns={shown.columns}
          lanes={lanes}
          counts={counts}
          archived={archived}
          period={donePeriod}
          outside={outside}
          now={now}
          onAdd={(column) => setEditor({ card: null, column })}
          cell={(card, col, lane) => {
            const key = keyOf(card);
            const isRenaming = renamingKey === key;
            return (
              <CardView
                t={t}
                core={core}
                card={card}
                column={col}
                projectLane={lane?.kind === 'project' || lane?.kind === 'fallback'}
                ctx={ctx}
                session={sessions.find((s) => s.id === card.session_id)}
                done={col.states.includes('done')}
                open={detail === key}
                renaming={isRenaming}
                dragging={drag.key === key}
                onClick={(e) => onCardClick(e, card)}
                onKeyDown={(e) => onKey(e, card, col)}
                onPointerDown={(e) => !isRenaming && movable(card) && drag.start(e, card)}
                onRenameSave={(next, restoreFocus) => {
                  setRenamingKey(null);
                  if (restoreFocus) focusAfter.current = key;
                  void renameCard(card, next).catch(() => {});
                }}
                onRenameCancel={(restoreFocus) => {
                  setRenamingKey(null);
                  if (restoreFocus) focusAfter.current = key;
                }}
              />
            );
          }}
        />
      )}
      {details}
      {!watching && panel}
      </div>
      {idleHidden > 0 && <div className="bepfoot">{t('board.watch.idleHidden', { n: idleHidden })}</div>}
      {drag.layer}
      {roadDrag.layer}
      {editor && shown && (
        <CardEditor
          t={t}
          card={editor.card}
          columns={shown.columns}
          column={editor.column}
          sessions={sessions}
          onSave={save(editor.card)}
          onDelete={() => remove(editor.card!)}
          onClose={() => setEditor(null)}
        />
      )}
      {!watching && columnsOpen && shown && <ColumnEditor t={t} columns={shown.columns} onPut={putColumns} onClose={() => setColumnsOpen(false)} />}
    </section>
  );
}

/** N10 (look 1117): a card of an ended side chat is not on the Board. */
const gone = (s: Session | undefined) => !!s && sideChatGone(s);
