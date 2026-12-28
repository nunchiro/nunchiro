// The composer's chip for the session's model and thinking level (`Opus 5.5 ↯ High ▾`) and what it puts in the shared
// popover. Opening and browsing send nothing. Model and level picks wait in a draft and go as one switch_model when the
// popover closes. Claude's Fast mode and Ultracode are toggles on the same request and go at once, with the draft.
// With no message sent yet, another agent's tab picks its models too: the close starts that agent instead (fresh.ts).
import { docT, ErrorDetails, isLowMemory, plainError, rawError, startOp } from '../errors';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { AcpRow, CoreClient } from '../api';
import { shownStatus, status, type AgentKind, type Session } from '../types';
import { blocked } from './blocked';
import { leaving, maybeFresh, startInstead, startLevels, startModels } from './fresh';
import { startChoice, type QuickKind } from '../NewSession';
import { INSTEAD } from '../PermissionNeeded';
import { CLAUDE_ORDER, efforts, fastModel, idName, modelLabel, modelText, models, reportedLabel, type Option, type Pick } from './catalog';
import { ModelPopover, shortName, useLevelName, type AgentTab, type LevelRow, type ModelRow } from './ModelPopover';
import { claudeDefault, familyOf, refreshSeen } from './seenModels';
import { AGENTS, agentName, HANDOFF_EVENT, handOff, lastOf } from '../chat/conversation'; // v2-3b
import { AGENTS_OFF, isOff, modelChoices, MODELS_OFF, useCustomModels, type AgentCli } from '../settings/agents/newDefaults';
import { useFeatureSetting } from '../settings/useFeatureSetting';
import { noteControl } from '../chat/commandRecord';
import { resetTime } from '../chat/LimitBand';
import { seenAt } from '../chat/stopped';
import './picker.css';
import { Icon } from '../icons/Icon';
import { AgentLogo } from '../tree/AgentLogo';
import { useHtmlLangT } from '../i18n/lib/useHtmlLangT';
import { useReported } from '../chat/ContextRing';
import { openSession } from '../tree';
import { useChipOpener } from '../chat/slashCommands';

/** Ticket 358: one ACP listing shared by every chip, since a listing runs each approved agent's `--version`. Read on first use,
 *  then only when `again`; a failed read is dropped so the next use reads again. */
let listing: { core: CoreClient; rows: Promise<AcpRow[]> } | undefined;
let listed: AcpRow[] = [];
export function acpRows(core: CoreClient, again: boolean): Promise<AcpRow[]> {
  if (again || listing?.core !== core) {
    const rows = core.acpAgents().then((r) => (listed = r.acp.filter((x) => x.acp && x.state === 'approved')));
    rows.catch(() => listing?.rows === rows && (listing = undefined));
    listing = { core, rows };
  }
  return listing!.rows;
}

/** `agent`: the tab id of another agent picked in a fresh session. */
type Draft = { model: Pick; effort: Pick; agent?: string };
type Row = { id: string; status: string };
/** The core reports a Claude switch as one send row; this is what the window sees of it. */
export type WithLog = Session & { model?: Pick; effort?: Pick; send_log?: Row[] };

export function Picker({ core, session, connected, onReplaced, sessions = [], onManage, disabledReason, running, typed }: { typed?: boolean; running?: string; disabledReason?: string; core: CoreClient; session: Session | null; connected: boolean; onReplaced: (old: string, next: Session) => void; sessions?: Session[]; onManage?: () => void }) {
  const s = session as WithLog | null;
  const t = useHtmlLangT(); // the composer's chips follow the window's language
  const levelName = useLevelName();
  const [off] = useFeatureSetting(MODELS_OFF);
  const [agentsOff] = useFeatureSetting(AGENTS_OFF);
  const [open, setOpen] = useState<{ keyboard: boolean; effort?: boolean } | null>(null);
  const [draft, setDraftState] = useState<Draft | null>(null); // the picks made in the open popover, sent when it closes
  // Mirrors `draft` for handlers that run twice before React renders (an outside press and a focus change): the first
  // close takes the draft out, so the second finds none and cannot send it again.
  const draftRef = useRef<Draft | null>(null);
  const setDraft = (d: Draft | null) => {
    draftRef.current = d;
    setDraftState(d);
  };
  const [confirmFast, setConfirmFast] = useState(false); // a fast toggle restarts Claude: asked once in the popover
  const [viewing, setViewing] = useState<string>(); // the agent tab shown, when not this session's
  useEffect(() => {
    if (open) return;
    setConfirmFast(false);
    setViewing(undefined);
  }, [open]);
  const custom = useCustomModels(core, open); // read again as the popover opens
  // The versions beside the Claude aliases, read when the window has a core and again as the popover opens.
  const [, setVersionsRead] = useState(0);
  useEffect(() => {
    if (connected) void refreshSeen(core).then(() => setVersionsRead((n) => n + 1));
  }, [core, connected, open]);
  const [busy, setBusy] = useState<string | null>(null);
  const [msg, setMsg] = useState<{ text: string; error: boolean; details?: string; anyway?: () => void } | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const anchor = useRef<HTMLSpanElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const model = s?.model ?? null;
  const effort = s?.effort ?? null;
  const ranAt = useReported(s?.id, 'effort'); // the effort the agent reported, when none was picked
  const why = disabledReason ?? blocked(t, s, connected, busy !== null);
  // Approved ACP agents have their own tabs (listed when the popover opens).
  const [acpAgents, setAcpAgents] = useState<AcpRow[]>(listed);
  useEffect(() => {
    if (!open && s?.kind !== 'acp') return;
    // The tabs list what is approved as the popover opens; an ACP chip uses the shared listing and reads it again only when
    // the popover opens on a model the listing lacks.
    const mine = listed.find((r) => r.name === s?.acp_agent)?.models;
    const again = !!open && (s?.kind !== 'acp' || !mine?.some((m) => m.value === s?.model));
    let live = true;
    acpRows(core, again).then(
      (rows) => live && setAcpAgents(rows),
      (e) => live && open && setMsg({ text: plainError(docT(), e), error: true, details: rawError(e) }),
    );
    return () => void (live = false);
  }, [core, open, s?.kind, s?.acp_agent, s?.model]);

  // Whether the core's transcript read found no message in this session; asked as the popover opens and kept until it
  // closes so an incoming transcript event never detaches the open tab's rows mid-click. A pick made before the answer
  // waits for it (`anew`); startInstead reads the snapshot and transcript again before replacing the session.
  const mayBeFresh = !!s && maybeFresh(s);
  const mayBeFreshRef = useRef(mayBeFresh);
  mayBeFreshRef.current = mayBeFresh;
  const [empty, setEmpty] = useState<string>();
  const emptyRead = useRef(Promise.resolve(false));
  // A message can reach the window between the opening and the close: the pick was made as a fresh one, so it still says
  // why nothing moved.
  const openedFresh = useRef(false);
  useEffect(() => {
    openedFresh.current = !!open && mayBeFreshRef.current;
    if (!open || !mayBeFreshRef.current || !s) {
      emptyRead.current = Promise.resolve(false);
      return setEmpty(undefined);
    }
    let live = true;
    emptyRead.current = core.handoffPreview(s.id).then(
      (r) => (r as { prompts?: number }).prompts === 0,
      () => false, // unread: the hand-off tabs stay, which lose nothing
    );
    void emptyRead.current.then((yes) => live && setEmpty(yes ? s.id : undefined));
    return () => void (live = false);
  }, [core, open, s?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  // A Claude switch ends when its send row is delivered or failed.
  const row = busy && s?.send_log?.find((r) => r.id === busy);
  useEffect(() => {
    if (!row || !['delivered', 'failed'].includes(row.status)) return;
    setBusy(null);
    setMsg(row.status === 'failed' ? { text: docT()('picker.switchFailed'), error: true } : null);
  }, [row]);
  useEffect(() => {
    setOpen(null);
    setDraft(null); // picks made for another session are not this one's
    setMsg(null);
  }, [s?.id]);
  // A "why not now" hint goes as soon as it no longer applies (the agent went idle); errors stay until the next pick.
  useEffect(() => setMsg((m) => (m && !m.error && m.text !== why ? null : m)), [why]);
  // A hand-off (from this popover, the palette or a chain link) moves on from this session: its stale message goes.
  useEffect(() => {
    const id = s?.id;
    const on = (e: Event) => (e as CustomEvent<{ from?: string }>).detail?.from === id && setMsg(null);
    window.addEventListener(HANDOFF_EVENT, on);
    return () => window.removeEventListener(HANDOFF_EVENT, on);
  }, [s?.id]);
  // OD28-01g: a `/model` or `/effort` from the composer opens this popover as a keyboard click does; `/effort` lands on the levels.
  const toModel = useChipOpener(s?.id, 'model');
  const toEffort = useChipOpener(s?.id, 'effort');
  useEffect(() => {
    if (open?.effort) document.querySelector<HTMLElement>('.pk-pop [data-menu="effort"] [tabindex="0"]')?.focus();
  }, [open]);
  // Claude's own refusal of ultracode shows beside the chip, as a failed switch does.
  const note = s?.modes?.note;
  useEffect(() => {
    if (note) setMsg({ text: note, error: true });
  }, [note]);
  // And its refusal of fast mode for the account.
  const fastNote = s?.modes?.fast_note;
  useEffect(() => {
    if (fastNote) setMsg({ text: fastNote, error: true });
  }, [fastNote]);

  if (!s || s.kind === 'shell') return null;
  const kind = s.kind;
  // An ACP session offers the models its agent reported (the core sends only those). The chip shows the running
  // model before the listing arrives, or if it fails; an agent with no model has no chip. Its effort stays the agent's.
  const acp = kind === 'acp' ? acpAgents.find((r) => r.name === s.acp_agent) : undefined;
  const reported = acp?.models ?? [];
  const free = empty === s.id;
  // A fresh ACP session keeps its chip with no model to name: it is the way to another agent.
  if (kind === 'acp' && !model && !reported.length && !mayBeFresh && !free) return null;
  const who = acp?.label ?? agentName(kind, s.acp_agent);
  const choices: Option[] = kind !== 'acp' ? modelChoices(kind, custom) : model && !reported.some((m) => m.value === model) ? [{ value: model, label: idName(model) }, ...reported] : reported;
  // A switch walks Claude's own picker, which lists only its models, so a custom id starts a new session.
  const switchable = (v: Pick) => kind !== 'claude' || models(kind).some((b) => b.value === v);

  const acpEfforts = acp?.efforts ?? [];
  const pending = s.pending_switch;
  const pendingState: 'queued' | 'applying' | 'failed' | null =
    !pending ? null : pending.state === 'applying' || pending.state === 'failed' ? pending.state : 'queued';
  const pendingModel: Pick = pending?.model ?? null;
  const pendingEffort: Pick = pending?.effort ?? null;
  const activeModel: Pick = pendingState === 'queued' || pendingState === 'applying' ? pendingModel : model;
  const activeEffort: Pick = pendingState === 'queued' || pendingState === 'applying' ? pendingEffort : effort;
  const wanted: Draft = draft ?? { model: activeModel, effort: activeEffort };
  /** The agent behind a tab id ("claude", "codex", "acp:<name>"). */
  const agentAt = (id: string) => {
    const row = acpAgents.find((r) => `acp:${r.name}` === id);
    const base: AgentKind = id.startsWith('acp:') ? 'acp' : (id as AgentKind);
    return { base, row, name: row?.label ?? agentName(base) };
  };
  const to = draft?.agent ? agentAt(draft.agent) : undefined;
  const toChoices = to ? startModels(to.base, custom, to.row) : [];
  const st = status(s);
  const isBusy = st === 'working' || st === 'waiting';

  const choose = async (next: { model: Pick; effort: Pick; fast?: boolean; ultracode?: boolean }) => {
    if (
      pendingState !== 'failed' &&
      next.model === activeModel &&
      next.effort === activeEffort &&
      next.fast === undefined &&
      next.ultracode === undefined
    )
      return;
    setMsg(null);
    setBusy('pending');
    // Claude records the toggle as a typed command; the chat event drawn now marks where its record comes after.
    const after = seenAt(s.id);
    try {
      const reply = (await core.request({ op: 'switch_model', id: s.id, ...next })) as { type: string; send?: Row; session?: Session };
      if (next.ultracode !== undefined && reply.type === 'delivery') noteControl(s.id, `/effort ultracode ${next.ultracode ? 'on' : 'off'}`, after);
      if (reply.type === 'started' && reply.session) {
        setBusy(null);
        onReplaced(s.id, reply.session);
      } else setBusy(reply.send?.id ?? null);
    } catch (e) {
      setBusy(null);
      setMsg({ text: plainError(docT(), e), error: true, details: rawError(e) });
    }
  };
  /** Starts the picked agent in this session's place; the tab and draft move to it, then the empty one closes. */
  const replace = async (pick: Required<Draft>, anyway = false) => {
    setMsg(null);
    setBusy('anew');
    try {
      const next = await startInstead(core, sessions, s, pick, anyway);
      setBusy(null);
      if (next === 'kept') return usual(pick, 'pk.notMoved');
      if (next === 'mode') {
        setMsg({ text: docT()('pk.modeKept', { who: agentAt(pick.agent).name }), error: true });
        return;
      }
      if (!next) return;
      onReplaced(s.id, next);
      await core.request({ op: 'close', id: s.id });
    } catch (e) {
      setBusy(null);
      const held = isLowMemory(e);
      setMsg({ text: held ? docT()('err.lowMemory.agent', { agent: agentAt(pick.agent).name }) : plainError(docT(), e), error: true, details: rawError(e), anyway: held ? () => void replace(pick, true) : undefined });
    }
  };
  /** What the pick does where the session cannot start anew: another agent's hands the chat over (an ACP session has no
   *  hand-off), its own agent switches (`choose`) or, on an id Claude's picker lacks, starts beside it (`startOn`). */
  const usual = (pick: Required<Draft>, why?: 'pk.notMoved' | 'pk.modeKept') => {
    if (pick.agent === tabId) return void (switchable(pick.model) ? choose({ model: pick.model, effort: pick.effort }) : startOn(pick.model));
    const { base, name } = agentAt(pick.agent);
    // OD28-01i: the other agent starts on the model and level picked for it.
    if (kind !== 'acp') handOff(s.id, base, base === 'acp' ? pick.agent.slice(4) : undefined, undefined, { model: pick.model, effort: pick.effort });
    if (why) setMsg({ text: docT()(why, { who: name }), error: true }); // after the hand-off, which clears this chip's message
  };
  /** A pick in a fresh session: waits for the transcript read of the popover's opening, then starts anew on it. */
  const anew = (pick: Required<Draft>, read = emptyRead.current) => {
    leaving.add(s.id); // the answer may still be on its way: an Enter now waits like one during the start
    void read.then((yes) => (leaving.delete(s.id), yes ? replace(pick) : usual(pick, 'pk.notMoved')));
  };
  /** Closes the popover without the draft, then does what the row was for. */
  const act = (run: () => void) => () => {
    draftRef.current = null;
    setOpen(null);
    setDraft(null);
    run();
  };
  const close = (refocus: boolean) => {
    const pending = draftRef.current;
    draftRef.current = null;
    setOpen(null);
    setDraft(null);
    // A fresh Codex has no conversation to resume yet (the core refuses its switch), so its own model is a new start too.
    const own = !!pending && !pending.agent && kind === 'codex' && mayBeFresh && (pending.model !== activeModel || pending.effort !== activeEffort);
    // After a message, another agent's pick hands the chat over to it on that model (OD28-01i).
    if (pending?.agent && !mayBeFresh) usual({ agent: pending.agent, model: pending.model, effort: pending.effort }, openedFresh.current ? 'pk.notMoved' : undefined);
    else if (pending && (pending.agent || own)) anew({ agent: pending.agent ?? tabId, model: pending.model, effort: pending.effort });
    else if (pending) void choose(pending);
    if (refocus) trigger.current?.focus();
  };
  // ACP `acpEfforts` describes only the currently running model; when switching to a different ACP model,
  // omit effort (`null`) so an incompatible level from the old model never causes a false Failed chip.
  const keepEffort = (m: Pick) => {
    const mine = to ? activeEffort : wanted.effort; // never a level drafted for another agent
    if (kind === 'acp') {
      if (m !== model) return null;
      const candidate = mine ?? effort;
      return acpEfforts.some((e) => e.value === candidate) ? candidate : null;
    }
    return efforts(kind, m).some((e) => e.value === mine) ? mine : null;
  };
  // The Default pill sits on the model the user's own settings name; the tick on the model this session
  // runs (its reported one when it was started on Default).
  const defaultAlias = kind === 'claude' ? claudeDefault() : '';
  const ran = kind === 'claude' ? (running && familyOf(running)) || null : null;
  const current = kind === 'claude' && wanted.model === null ? ran : wanted.model;
  // A Default session that runs Opus stays on Default when Opus is picked.
  const pickModel = (m: Pick) => {
    const next = kind === 'claude' && activeModel === null && m === ran ? null : m;
    setDraft({ model: next, effort: keepEffort(next) });
  };
  // A custom id Claude's picker cannot switch to starts a new Claude session in this folder on it.
  // A low-memory hold offers Start anyway, the same start past it.
  const startOn = async (m: Pick, anyway = false) => {
    setMsg(null);
    try {
      const reply = (await core.request(startOp({ op: 'start', session: { kind, project: s.cwd, model: m, effort: null, resume: null, ...(s.account ? { account: s.account } : {}) } }, anyway), undefined, INSTEAD)) as { session?: Session };
      if (reply.session) openSession(reply.session.id);
    } catch (e) {
      const held = isLowMemory(e);
      setMsg({ text: held ? docT()('err.lowMemory.agent', { agent: agentName(kind) }) : plainError(docT(), e), error: true, details: rawError(e), anyway: held ? () => void startOn(m, true) : undefined });
    }
  };
  const modes = s.modes ?? {};
  const fastOk = fastModel(wanted.model, running);
  const fastOn = modes.fast === true;
  // On but paused, as Claude's faint ↯ and its notice say; a paused mark never reads as on.
  const cooldown = fastOn ? modes.fast_cooldown : undefined;
  const fastWord = t(cooldown ? 'pk.fastCooling' : 'pk.fastOn');
  const firstReply = kind === 'claude' && !s.completion_seq;

  const levelWord = (e: string) => (kind === 'acp' ? (acpEfforts.find((o) => o.value === e)?.label ?? e) : levelName(e));
  const nameModel = (m: Pick, rep?: string) => modelLabel(kind, m, choices) || reportedLabel(kind, m ?? rep ?? '') || (kind === 'acp' && m ? idName(m) : m) || t('mw.picker.defaultRow');

  // What the popover holds. A model turned off leaves the list, except the one this session runs on.
  const shown = choices.filter((o) => o.value === model || (!isOff(off, kind, o.value, s.acp_agent) && (kind !== 'claude' || o.value !== null)));
  const main = kind === 'claude' ? CLAUDE_ORDER.flatMap((a) => shown.filter((o) => o.value === a)) : shown;
  const yours = kind === 'claude' ? shown.filter((o) => !switchable(o.value)) : [];
  const tabId = kind === 'acp' ? `acp:${s.acp_agent}` : kind;
  const pill = (text: string, amber = false) => <span className={amber ? 'pk-pill amber' : 'pk-pill'}>{text}</span>;
  const modelRow = (o: Option, checked: boolean, pick: () => void, extra?: Partial<ModelRow>): ModelRow => ({
    key: `${tabId}:${o.value ?? ''}`,
    label: o.value === null ? t('mw.picker.defaultRow') : o.label,
    checked,
    pick,
    ...extra,
  });
  const ownTab: AgentTab = {
    id: tabId,
    name: who,
    logo: <AgentLogo kind={kind} name={kind === 'acp' ? (s.acp_agent ?? who) : undefined} size={18} />,
    heading: t('mw.picker.modelGroup', { who }),
    rows: main.map((o) =>
      modelRow(o, !to && o.value === current, () => pickModel(o.value), {
        pill: kind === 'claude' && o.value === defaultAlias ? pill(t('mw.picker.defaultRow')) : undefined,
        note: kind === 'codex' && o.value === null && wanted.model === null && running ? reportedLabel(kind, running) : undefined,
      }),
    ),
    extra: yours.length ? { heading: t('pk.yourModels', { who }), rows: yours.map((o) => modelRow(o, !to && o.value === model, act(() => o.value !== model && (free ? anew({ agent: tabId, model: o.value, effort: null }) : void startOn(o.value))))) } : undefined,
  };
  /** Another agent's models, as a new session of it starts on them; `Default` only where a start can take it. */
  const startRows = (id: string, withDefault: boolean): ModelRow[] => {
    const { base, row } = agentAt(id);
    return startModels(base, custom, row)
      .filter((o) => (withDefault || o.value !== null) && !isOff(off, base, o.value, row?.name))
      .map((o) => ({
        key: `${id}:${o.value ?? ''}`,
        label: o.value === null ? t('mw.picker.defaultRow') : o.label,
        checked: draft?.agent === id && draft.model === o.value,
        pick: () => {
          const { effort } = startChoice(sessions, null, id as QuickKind, s.project, { model: o.value });
          // OD28-01i: an ACP agent's saved level only while it still lists it; the core refuses an unlisted one.
          const listed = base !== 'acp' || !!row?.efforts?.some((e) => e.value === effort);
          setDraft({ agent: id, model: o.value, effort: listed ? effort : null });
        },
      }));
  };
  // Another agent's tab hands this chat over; choosing it starts nothing (Enter does). OD28-01i: its models start it on
  // one (the popover's close hands over); the action starts it as it last ran. A hand-off has no Default to start on.
  const handTab = (id: string, name: string, logo: ReactNode, words: string, run: () => void): AgentTab => ({
    id,
    name,
    logo,
    heading: t('mw.picker.handoff'),
    explain: t('pk.handNote', { who: name }),
    rows: startRows(id, false),
    actions: [{ id: `handoff-${id}`, label: words, run: act(run) }],
  });
  // With nothing said yet there is nothing to hand over: the other agent's tab picks its model, as the start screen does.
  const freeTab = (id: string): AgentTab => {
    const { base, row, name } = agentAt(id);
    return {
      id,
      name,
      logo: <AgentLogo kind={base} name={row?.name} size={18} />,
      heading: t('mw.picker.modelGroup', { who: name }),
      rows: startRows(id, true),
    };
  };
  const others = [...AGENTS.filter((k) => !agentsOff.includes(k as AgentCli)), ...acpAgents.map((r) => `acp:${r.name}`)].filter((id) => id !== tabId);
  const handTabs = free
    ? others.map(freeTab)
    : kind === 'acp'
      ? []
      : [
          ...AGENTS.filter((k) => k !== kind && !agentsOff.includes(k as AgentCli)).map((k) => {
            const last = lastOf(k, sessions);
            // No model named leaves the model out ("Codex · Default · Default" read as two defaults).
            const named = modelLabel(k, last?.model ?? null, modelChoices(k, custom));
            const words = [agentName(k), named, last?.account ?? t('usage.own')].filter(Boolean).join(' · ');
            return handTab(k, agentName(k), <AgentLogo kind={k} size={18} />, words, () => handOff(s.id, k));
          }),
          // An approved ACP agent; the core starts it (the start checks the approval again) on Enter.
          ...acpAgents.map((r) => handTab(`acp:${r.name}`, r.label, <AgentLogo kind="acp" name={r.name} size={18} />, `${r.label} · ACP`, () => handOff(s.id, 'acp', r.name))),
        ];
  const order = kind === 'acp' && !free ? [tabId] : [...AGENTS, ...acpAgents.map((r) => `acp:${r.name}`)];
  // Another agent's tab shows no level of this one: its own come with a model picked there.
  const browsing = (free || kind !== 'acp') && !!viewing && viewing !== draft?.agent && others.includes(viewing) ? agentAt(viewing) : undefined;
  const tabs = [ownTab, ...handTabs].sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));

  // Levels: Claude's (no Default row: a running session cannot be sent back to it), Codex's per-model reasoning levels
  // ("ultra" is one), or the thought levels an ACP agent listed for the model it runs.
  const levelList: Option[] = to ? startLevels(to.base, wanted.model, to.row) : kind === 'acp' ? (wanted.model === model ? acpEfforts : []) : efforts(kind, wanted.model).filter((o) => kind !== 'claude' || o.value !== null);
  const fastest = kind === 'claude' ? 'max' : 'ultra';
  const shownLevel = wanted.effort ?? (ranAt || null); // the reported level ticks too
  const levels: LevelRow[] = levelList.map((o) => ({
    key: o.value ?? '',
    label: (to?.base ?? kind) !== 'acp' ? levelName(o.value) : o.value === null ? t('mw.picker.defaultRow') : o.label,
    checked: o.value === (to ? wanted.effort : shownLevel),
    pill: !to && kind !== 'acp' && o.value === fastest ? pill(`⚠ ${t('pk.fastest')}`, true) : undefined,
    pick: () => setDraft({ agent: draft?.agent, model: wanted.model, effort: o.value }),
  }));

  /** A switch row (Fast mode, Ultracode): on, off, or not read yet (dashed). */
  const toggle = (key: string, text: string, on: boolean | undefined, disabled: boolean, run: () => void, extra?: ReactNode) => (
    <li key={key} role="none">
      <button type="button" role="menuitemcheckbox" aria-checked={on === undefined ? 'mixed' : on} aria-disabled={disabled || undefined} data-toggle={key} tabIndex={levels.length ? -1 : 0} className={disabled ? 'pk-dim' : undefined} onClick={() => !disabled && run()}>
        <span className="pk-lab">{text}</span>
        {extra}
        {on === undefined && <span className="pk-val">{t('pk.notRead')}</span>}
        <span className={`pk-tg${on ? ' on' : ''}${on === undefined ? ' unk' : ''}${disabled ? ' dis' : ''}`} aria-hidden />
      </button>
    </li>
  );
  const sep = (key: string) => <li key={key} role="separator" className="pk-sep" />;
  const group = (key: string, text: string) => (
    <li key={key} role="presentation" className="pk-group">
      {text}
    </li>
  );
  /** A note; `under`: the sentence of the row above it, set right under that row. */
  const help = (key: string, text: string, under = false) => (
    <li key={key} role="presentation" className={under ? 'pk-help pk-why' : 'pk-help'}>
      {text}
    </li>
  );
  const fastRun = () => void choose({ ...wanted, fast: !fastOn });
  const more = (
    <>
      {/* A switch typed into Claude, so it needs an idle turn. */}
      {kind === 'claude' && (
        <>
          {sep('s1')}
          {toggle('ultracode', 'Ultracode', modes.ultracode, isBusy, act(() => void choose({ ...wanted, ultracode: modes.ultracode !== true })))}
          {isBusy && help('ultra-busy', t('walk10.picker.notIdle', { status: t(`mw.status.${shownStatus(s)}`) }), true)}
          {modes.ultracode === true && help('ultra-why', t('pk.ultracodeOn'))}
          {modes.note && help('ultra-note', modes.note)}
          {/* Fast mode, per session: a toggle restarts Claude into this conversation (its /fast would save the user's
              default for every session), after one confirm when the window's box holds a draft. */}
          {sep('s3')}
          {group('fast-group', t('pk.fastGroup'))}
          {toggle(
            'fast',
            t('pk.fastEnable'),
            fastOn,
            (!fastOk && !fastOn) || firstReply || isBusy,
            () => {
              if (!typed) return act(fastRun)();
              setConfirmFast(true);
              setTimeout(() => document.querySelector<HTMLElement>('.pk-pop [data-item="fast-restart"]')?.focus(), 0);
            },
            fastOn && pill(t('pk.credits'), true),
          )}
          {/* Claude's own words under the switch: why it turned fast mode off, or the pause and its end. */}
          {!fastOn && modes.fast_note && help('fast-note', modes.fast_note, true)}
          {cooldown && help('fast-cooldown', !cooldown.text ? t('pk.fastCooldown') : cooldown.until ? t('pk.fastCooldownUntil', { why: cooldown.text, time: resetTime(cooldown.until) }) : cooldown.text, true)}
          {/* Before the first reply there is no conversation to resume (the core refuses too). */}
          {!fastOk && !fastOn ? help('fast-why', t('pk.fastWrongModel'), true) : firstReply ? help('fast-first', t('pk.fastFirstReply')) : isBusy ? help('fast-busy', t('walk10.picker.notIdle', { status: t(`mw.status.${shownStatus(s)}`) }), true) : help('fast-restart-why', t('pk.fastRestart'))}
          {confirmFast && help('fast-draft', t('pk.fastDraft'))}
          {confirmFast && (
            <li role="none">
              <button type="button" role="menuitem" data-item="fast-restart" onClick={act(fastRun)}>
                <span className="pk-lab">{t('pk.fastRestartGo')}</span>
              </button>
            </li>
          )}
          {sep('s4')}
          {help('effort-help', t('pk.effortHelp'))}
        </>
      )}
      {kind === 'codex' && help('codex-help', t('pk.codexHelp'))}
    </>
  );

  // The chip: the model and the level. `at`: where the word that gives way ends ("Claude · " of "Claude · Opus"); that word
  // is never drawn (picker.css), the tooltip and accessible name keep it.
  const chipModel = draft ? draft.model : model;
  const chipEffort = draft ? draft.effort : effort;
  const chipBase = to?.base ?? kind;
  const chipAgent = to ? to.row?.name : s.acp_agent;
  const text = modelText(to?.name ?? who, chipBase, chipModel, to ? toChoices : choices, to ? undefined : running);
  const at = text.includes(' · ') ? text.indexOf(' · ') + 3 : 0;
  const reportedEffort = kind === 'acp' || to ? '' : ranAt || '';
  const chipWord = (e: string) => (to ? (to.base === 'acp' ? (to.row?.efforts?.find((o) => o.value === e)?.label ?? e) : levelName(e)) : levelWord(e));
  const level = chipEffort ? chipWord(chipEffort) : reportedEffort ? chipWord(reportedEffort) : '';
  const fast = fastOn && kind === 'claude' && !to;
  const ultracode = modes.ultracode === true && kind === 'claude' && !to;
  // `also`: what the chip draws after the name, in words, for the tooltip and the accessible name.
  const also = `${fast ? ` · ${fastWord}` : ''}${level ? ` · ${t('mw.picker.effortChip', { level })}` : ''}${ultracode ? ' · ultracode' : ''}`;
  const label = t('mw.picker.model');
  const show = (keyboard: boolean, effort?: boolean) => {
    if (why) return setMsg({ text: why, error: false });
    setOpen({ keyboard, effort });
  };
  if (!disabledReason) {
    toModel.current = () => show(true);
    if (levels.length) toEffort.current = () => show(true, true);
  }

  const pendingNote = (() => {
    if (!pending || !pendingState) return null;
    const fromModel = nameModel(model, running);
    const toModel = nameModel(pendingModel);
    const modelChanged = pendingModel !== model;
    const effortChanged = pendingEffort !== effort && !(kind === 'acp' && pendingEffort === null);
    const nameEffort = (e: Pick) => (e ? levelWord(e) : t('mw.picker.defaultRow'));
    const from = modelChanged ? fromModel : effort ? levelWord(effort) : t('mw.picker.defaultRow');
    const to = modelChanged && effortChanged ? `${toModel} · ${nameEffort(pendingEffort)}` : modelChanged ? toModel : nameEffort(pendingEffort);
    const words =
      pendingState === 'applying'
        ? t('pk.pendingApplying', { to })
        : pendingState === 'failed'
          ? t('pk.pendingFailed', { reason: pending.error ?? docT()('picker.switchFailed'), model: from })
          : t('pk.pendingNext', { to });
    return { text: words, keep: t('pk.keepModel', { model: from }) };
  })();
  return (
    <div className="pk" ref={root}>
      {msg && (
        <span className="pk-msg" role="status" data-error={msg.error || undefined}>
          <span className="pk-msg-t">{msg.text}</span>
          {msg.anyway && (
            <button type="button" className="btn" data-tip={docT()('err.startAnyway.tip')} onClick={msg.anyway}>
              {docT()('err.startAnyway')}
            </button>
          )}
          <ErrorDetails t={docT()} details={msg.details} />
        </span>
      )}
      {busy && !pendingState && (
        <span className="pk-msg" role="status">
          {t('mw.picker.switching')}
        </span>
      )}
      <span className="pk-anchor" ref={anchor}>
        <button
          ref={trigger}
          type="button"
          className="chip pk-chip"
          aria-haspopup="dialog"
          aria-expanded={!!open}
          disabled={!!disabledReason}
          aria-disabled={why !== null}
          aria-label={why ? t('rest.shell.picker.ariaWhy', { label, text: text + also, why }) : t('rest.shell.picker.aria', { label, text: text + also })}
          title={why ? `${text}${also} · ${why}` : t('mw.picker.onlyThis', { text: text + also, label })}
          data-picker="model"
          // Keeps a Hangul composition in the composer intact: a mouse open does not take focus from it.
          onMouseDown={(e) => e.preventDefault()}
          onClick={(e) => (open ? close(!!document.activeElement?.closest('.pk-pop')) : show(e.detail === 0))} // keyboard activation moves focus into the popover
          onKeyDown={(e) => {
            if (e.code !== 'ArrowDown' && e.code !== 'ArrowUp') return;
            e.preventDefault();
            show(true);
          }}
        >
          {(chipBase !== 'acp' || chipAgent?.toLowerCase() === 'antigravity') && <AgentLogo kind={chipBase} name={chipAgent ?? undefined} size={12} />}
          {/* One line high and wrapping: in a narrow chip the level (or a mark) goes whole to the hidden second line, so the
              model's name keeps the room. */}
          <span className="pk-words">
            {/* The name is drawn second in line order, so it never shares a cut with the word before it. */}
            <span className="pk-text">
              {at > 0 && <span className="pk-agent">{text.slice(0, at)}</span>}
              <span className="pk-name">{text.slice(at)}</span>
            </span>
            {fast && (
              <span className={cooldown ? 'pk-fast cooling' : 'pk-fast'} title={fastWord} aria-label={fastWord}>
                ↯
              </span>
            )}
            {level && ' '}
            {level && <span className="pk-level">{level}</span>}
            {ultracode && ' '}
            {ultracode && <span className="pk-ultra">· ultracode</span>}
          </span>{' '}
          <Icon name="triangle-down" size={12} />
        </button>
        {open && (
          <ModelPopover
            anchor={anchor}
            label={t('composer.landing.agentMenu')}
            tabs={tabs}
            agent={tabId}
            focus={open.keyboard}
            onClose={close}
            onView={setViewing}
            notice={isBusy ? t(kind === 'codex' ? 'pk.nextTurnCodex' : 'pk.nextTurn') : undefined}
            effort={browsing ? { model: browsing.name, levels: [], empty: t('pk.levelPickModel') } : { model: shortName(to ? toChoices.find((o) => o.value === wanted.model)?.label || t('mw.picker.defaultRow') : nameModel(current ?? wanted.model, running)), heading: chipBase === 'codex' ? t('pk.reasoning') : chipBase === 'acp' ? t('pk.thinking') : undefined, levels, empty: !to && acpEfforts.length && wanted.model !== model ? t('pk.levelAfter') : undefined, more: !to && (kind === 'claude' || (kind === 'codex' && levels.length > 0)) ? more : undefined }}
            footer={
              kind !== 'acp' ? (
                <button type="button" className="pk-manage" data-item="manage" onClick={act(() => onManage?.())}>
                  {t('pk.manage')}
                </button>
              ) : undefined
            }
          />
        )}
      </span>
      {pendingNote && pendingState && (
        <span className="pk-pend" role="status" data-pending-switch={pendingState} title={pendingNote.text}>
          <span className="pk-pend-t">{pendingNote.text}</span>
          <button
            type="button"
            className="pk-x"
            aria-label={pendingNote.keep}
            title={pendingNote.keep}
            disabled={pendingState === 'applying' || busy !== null}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => void choose({ model, effort })}
          >
            ×
          </button>
        </span>
      )}
    </div>
  );
}
