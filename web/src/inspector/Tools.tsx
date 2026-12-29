// The Inspector's Schedules section, its Skills / Plugins / MCP accordions and the quiet "restart to apply" mark. The
// schedules are the window's one list (schedule/schedules.ts); ✎ and ⚙ open the Schedules widget (no Settings page of that
// name). The tools are the extensions list of the Mac that runs the session, as Settings > Skills & hooks reads it: the skills and plugins switched
// on, and the MCP servers the session's agent gets.
import { Icon } from '../icons/Icon';
import { useCallback, useEffect, useState, type ReactNode } from 'react';
import type { CoreClient, ToolUpdate } from '../api';
import { EXTENSIONS_LIST, type ExtItem, type ExtList } from '../features/extensions';
import { restartKeeping } from '../features/restart-keeping';
import { lineError, rawError } from '../errors';
import { onMachine, readMachineSettings } from '../settings/shell/machineCore';
import { openSchedules, pauseSchedule, refreshSchedules, runScheduleNow, useScheduleList, whenWords } from '../schedule/schedules';
import { useCoreFeature } from '../settings/useFeatureSetting';
import type { T } from '../tree/state';
import { agentState, type Session } from '../types';
import { Ico, tipped } from './Parts';
import { Section } from './Section';

/** Runs an action and keeps its refusal, to be shown where the button is. */
function useSaid(t: T): [said: ReactNode, act: (run: () => Promise<unknown>) => void] {
  const [error, setError] = useState<{ e: unknown } | null>(null);
  const act = useCallback((run: () => Promise<unknown>) => {
    setError(null);
    run().catch((e: unknown) => setError({ e }));
  }, []);
  const said = error && (
    <p className="insp-note insp-under" role="alert" {...tipped(rawError(error.e))}>
      {lineError(t, error.e)}
    </p>
  );
  return [said, act];
}

/** The schedules of the session's project, each with its switch, ▶ run now and ✎ edit; ⚙ opens the Schedules widget. */
export function Schedules({ core, session, t }: { core: CoreClient; session: Session; t: T }) {
  const list = useScheduleList();
  const [open, setOpen] = useState(false);
  const [said, act] = useSaid(t);
  useEffect(() => void (list === null && refreshSchedules(core)), [core, list]);
  const mine = (list ?? []).filter((s) => s.run.project === session.project);
  if (session.machine)
    return (
      <Section id="schedules" title={t('schedule.title')} open={open} onToggle={setOpen}>
        <p className="insp-note insp-under">{t('inspector.farSchedules', { machine: session.machine })}</p>
      </Section>
    );
  if (!mine.length) return null;
  const gear = (
    <button type="button" className="insp-icon" aria-label={t('inspector.openSchedules')} title={t('inspector.openSchedules')} onClick={() => openSchedules()}>
      <Icon name="gear" size={14} />
    </button>
  );
  return (
    <Section id="schedules" title={t('schedule.title')} open={open} onToggle={setOpen} count={String(mine.length)} aside={gear}>
      <ul className="insp-list">
        {mine.map((s) => ({ ...s, name: s.run.label || s.run.kind })).map(({ name, ...s }) => (
          <li className="insp-row" key={s.id} data-schedule={s.id}>
            <span className="insp-grow insp-stack">
              <span className="insp-cut">{name}</span>
              <span className="insp-dim insp-small">{whenWords(t, s)}</span>
            </span>
            <button type="button" className="insp-icon" aria-label={t('inspector.runNow', { name })} onClick={() => act(() => runScheduleNow(core, s.id))}>
              <Icon name="triangle-right" size={14} />
            </button>
            <button type="button" className="insp-icon" aria-label={t('inspector.editSchedule', { name })} onClick={() => openSchedules(s.id)}>
              <Icon name="pencil" size={12} />
            </button>
            <button type="button" className="insp-switch" role="switch" aria-checked={!s.paused} aria-label={t('inspector.scheduleOn', { name })} onClick={() => act(() => pauseSchedule(core, s.id, !s.paused))} />
          </li>
        ))}
      </ul>
      {said}
    </Section>
  );
}

/** The signs of the three kinds, as drawn: a book, a plug, the mark of MCP. */
const SIGNS: Record<string, string> = {
  skills: 'M8 4.2c-1.4-1-3.3-1.2-5.2-.8v8.4c1.9-.4 3.8-.2 5.2.8m0-8.4c1.4-1 3.3-1.2 5.2-.8v8.4c-1.9-.4-3.8-.2-5.2.8m0-8.4v8.4',
  plugins: 'M10.8 2.4 8.6 4.6M13.6 5.2 11.4 7.4M6.5 3.8l5.7 5.7-1.6 1.6a3.2 3.2 0 0 1-4.5 0l-1.2-1.2a3.2 3.2 0 0 1 0-4.5l1.6-1.6ZM5.2 10.8 2.5 13.5',
  mcp: 'M2.5 9.8 7 5.3a2.1 2.1 0 0 1 3 3L6.8 11.5M6.2 12.1l4.5-4.5a2.1 2.1 0 1 1 3 3l-2.6 2.6M10.2 13.4l2.3-2.3',
};
const ENABLED = 'extensions.enabled';
const DEFAULT_ON = ['nunchiro'];

function Acc({
  id,
  title,
  count,
  rows,
  note,
}: {
  id: string;
  title: string;
  count: string;
  rows: { key: string; name: string; tag: string }[];
  note?: { state: string; text: string };
}) {
  const [open, setOpen] = useState(false);
  return (
    <div className="insp-tool" data-tool={id}>
      <button type="button" className="insp-acc" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Ico>
          <svg className="insp-sign" data-tool={id} width={14} height={14} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.5} strokeLinecap="round" strokeLinejoin="round">
            <path d={SIGNS[id]} />
          </svg>
        </Ico>
        <span className="insp-grow">{title}</span>
        <span className="insp-count">{count}</span>
        <Icon name="chevron-down" size={12} />
      </button>
      {open && (
        <>
          {note && (
            <p className="insp-note insp-sublist" data-native-mcp={note.state}>
              {note.text}
            </p>
          )}
          {rows.length > 0 && (
            <ul className="insp-list insp-sublist">
              {rows.map((r) => (
                <li className="insp-row" key={r.key}>
                  <span className="insp-mono insp-cut insp-grow">{r.name}</span>
                  <span className="insp-tag">{r.tag}</span>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </div>
  );
}

/** As the core at a launch: a stored value that is no list of ids counts as the default. */
const idsOn = (v: unknown): string[] => (Array.isArray(v) && v.every((id) => typeof id === 'string') ? v : DEFAULT_ON);

/** The extensions list and what is on, of the Mac that runs the session: another Mac is only read, through its link. */
function useTools(core: CoreClient, machine: string | undefined) {
  const [read, setRead] = useState<{ of?: string; list?: ExtList; on?: string[]; error?: unknown } | null>(null);
  const [here] = useCoreFeature<string[]>(ENABLED, DEFAULT_ON, core);
  useEffect(() => {
    let live = true;
    const far = machine && Promise.all([core.request(onMachine(machine, EXTENSIONS_LIST)), readMachineSettings(core, machine)]);
    (far ? far.then(([list, set]) => ({ list: list as ExtList, on: idsOn((set as { settings?: { features?: Record<string, unknown> } }).settings?.features?.[ENABLED]) })) : core.request(EXTENSIONS_LIST).then((list) => ({ list: list as ExtList }))).then(
      (r) => live && setRead({ of: machine, ...r }),
      (error: unknown) => live && setRead({ of: machine, error }),
    );
    return () => void (live = false);
  }, [core, machine]);
  const mine = read && read.of === machine ? read : null;
  return { list: mine?.list, error: mine?.error, enabled: machine ? (mine?.list && (mine as { on?: string[] }).on) || DEFAULT_ON : here };
}

/** Tools and grants: Skills ▾, Plugins ▾ (hidden at 0), MCP ▾. */
export function ToolsSection({ core, session, t }: { core: CoreClient; session: Session; t: T }) {
  const { list, enabled, error } = useTools(core, session.machine);
  const [open, setOpen] = useState(false);
  if (!list)
    return session.machine && error ? (
      <Section id="tools" title={t('inspector.tools')} open={open} onToggle={setOpen}>
        <p className="insp-note insp-under" role="group" {...tipped(rawError(error))}>
          {t('inspector.farTools', { machine: session.machine })}
        </p>
      </Section>
    ) : null;
  const on = (i: ExtItem) => enabled.includes(i.id);
  const tag = (i: ExtItem) => (i.source === 'default' ? t('inspector.builtIn') : t('inspector.custom'));
  const skills = list.items.filter((i) => on(i) && i.kind === 'skill');
  const plugins = list.items.filter((i) => on(i) && i.kind === 'plugin');
  // Surface effective grants when present (authoritative across Claude, Codex, and ACP); fall back to launch scope for older rows.
  const grants = session.effective_grants;
  const nativeMcp =
    grants?.native_mcp === 'off' || session.no_mcp
      ? []
      : list.mcp.filter((m) => m.agent === session.kind);
  const ownRows = grants
    ? grants.mcp_servers.map((name, i) => ({ key: `nunchiro:${name}:${i}`, name, tag: t('inspector.own') }))
    : session.no_mcp
      ? []
      : list.own
          .filter((m) => {
            const locked = session.kind === 'claude' && !!session.home_lock;
            return !m.changed && (locked ? m.home_only && !m.project : !m.home_only && (!m.project || m.project === session.project));
          })
          .map((m, i) => ({ key: `${m.agent}:${m.name}:${i}`, name: m.name, tag: t('inspector.own') }));
  const mcpRows = [...nativeMcp.map((m, i) => ({ key: `${m.agent}:${m.name}:${i}`, name: m.name, tag: m.agent })), ...ownRows];
  const nativeNote = grants
    ? {
        state: grants.native_mcp,
        text: grants.native_mcp === 'off' ? t('inspector.nativeMcpOff') : t('inspector.nativeMcpInherited'),
      }
    : undefined;
  const acpInheritsNative = session.kind === 'acp' && grants?.native_mcp === 'inherit';
  const mcpCount = acpInheritsNative
    ? mcpRows.length > 0
      ? `${mcpRows.length} · ${t('inspector.nativeMcpInherited')}`
      : t('inspector.nativeMcpInherited')
    : `${mcpRows.length}${grants?.native_mcp === 'off' ? ` · ${t('inspector.nativeOff')}` : ''}`;
  const total = skills.length + plugins.length + mcpRows.length;
  return (
    <Section id="tools" title={t('inspector.tools')} open={open} onToggle={setOpen} count={total || !acpInheritsNative ? t('inspector.nOn', { n: total }) : undefined}>
      <Acc id="skills" title={t('inspector.skills')} count={String(skills.length)} rows={skills.map((i) => ({ key: i.id, name: i.name, tag: tag(i) }))} />
      {plugins.length > 0 && <Acc id="plugins" title={t('inspector.plugins')} count={String(plugins.length)} rows={plugins.map((i) => ({ key: i.id, name: i.name, tag: tag(i) }))} />}
      <Acc id="mcp" title={t('inspector.mcp')} count={mcpCount} rows={mcpRows} note={nativeNote} />
    </Section>
  );
}

const TOOL: Record<string, ToolUpdate['tool']> = { claude: 'claude', codex: 'codex' };

/** The dotted number in an agent's `--version` line (`2.1.310 (Claude Code)`, `codex-cli 0.41.0`), as the core takes the
 *  installed one (agent_update.rs); null for `unknown` and any line without one. */
const versionIn = (line: string | null) =>
  line
    ?.split(/\s+/)
    .map((w) => w.replace(/^v+/, ''))
    .find((w) => /^\d{1,9}(\.\d{1,9}){1,3}$/.test(w)) ?? null;

function newer(a: string, b: string) {
  const [x, y] = [a, b].map((v) => v.split('.').map(Number));
  for (let i = 0; i < 4; i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
  return false;
}

/** A quiet mark beside Restart when the installed agent is newer than the one this session runs. Never sends /restart:
 *  the owner's press restarts, keeping the conversation (restartKeeping). */
export function RestartHint({ core, session, t }: { core: CoreClient; session: Session; t: T }) {
  const [installed, setInstalled] = useState<string | null>(null);
  const tool = TOOL[session.kind];
  useEffect(() => {
    if (!tool || session.machine) return;
    let live = true;
    core.agentUpdates().then(
      (r) => live && setInstalled(r.rows.find((x) => x.tool === tool)?.installed ?? null),
      () => {},
    );
    return () => void (live = false);
  }, [core, tool, session.machine]);
  const [said, act] = useSaid(t);
  const running = versionIn(session.agent_version);
  const next = versionIn(installed);
  if (!next || !running || !newer(next, running) || agentState(session) !== 'running') return null;
  return (
    <div className="insp-restart">
      <div className="insp-row">
        <span className="insp-dim insp-grow">{t('inspector.restartToApply', { from: running, to: next })}</span>
        <button type="button" className="btn sm" onClick={() => act(() => restartKeeping(core, session))}>
          {t('inspector.restart')}
        </button>
      </div>
      {said}
    </div>
  );
}
