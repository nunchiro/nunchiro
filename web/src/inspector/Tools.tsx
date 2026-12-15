// The Inspector's Schedules section, its Skills / Plugins / MCP accordions and the quiet "restart to apply" mark. The
// schedules are the window's one list (schedule/schedules.ts); ✎ and ⚙ open the Schedules widget (no Settings page of that
// name). The tools are this Mac's extensions list as Settings > Skills & hooks reads it: the skills and plugins switched
// on, and the MCP servers the session's agent gets.
import { Icon } from '../icons/Icon';
import { useEffect, useState } from 'react';
import type { CoreClient, ToolUpdate } from '../api';
import { EXTENSIONS_LIST, type ExtItem, type ExtList } from '../features/extensions';
import { restartKeeping } from '../features/restart-keeping';
import { openSchedules, pauseSchedule, refreshSchedules, runScheduleNow, useScheduleList, whenWords } from '../schedule/schedules';
import { useCoreFeature } from '../settings/useFeatureSetting';
import type { T } from '../tree/state';
import { agentState, type Session } from '../types';
import { Section } from './Section';

/** The schedules of the session's project, each with its switch, ▶ run now and ✎ edit; ⚙ opens the Schedules widget. */
export function Schedules({ core, session, t }: { core: CoreClient; session: Session; t: T }) {
  const list = useScheduleList();
  const [open, setOpen] = useState(true);
  useEffect(() => void (list === null && refreshSchedules(core)), [core, list]);
  const mine = (list ?? []).filter((s) => s.run.project === session.project);
  if (session.machine || !mine.length) return null;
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
            <button type="button" className="insp-icon" aria-label={t('inspector.editSchedule', { name })} onClick={() => openSchedules(s.id)}>
              <Icon name="pencil" size={12} />
            </button>
            <button type="button" className="insp-icon" aria-label={t('inspector.runNow', { name })} onClick={() => void runScheduleNow(core, s.id).catch(() => {})}>
              <Icon name="triangle-right" size={14} />
            </button>
            <button type="button" className="insp-switch" role="switch" aria-checked={!s.paused} aria-label={t('inspector.scheduleOn', { name })} onClick={() => void pauseSchedule(core, s.id, !s.paused).catch(() => {})} />
          </li>
        ))}
      </ul>
    </Section>
  );
}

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
        <span className="insp-tool-mark" data-tool={id} aria-hidden="true" />
        <strong className="insp-grow">{title}</strong>
        <span className="insp-dim">{count}</span>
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

/** Skills ▾, Plugins ▾ (hidden at 0), MCP ▾ for a session on this Mac. */
export function ToolsSection({ core, session, t }: { core: CoreClient; session: Session; t: T }) {
  const [list, setList] = useState<ExtList | null>(null);
  const [enabled] = useCoreFeature<string[]>(ENABLED, DEFAULT_ON, core);
  const [open, setOpen] = useState(true);
  useEffect(() => {
    if (session.machine) return;
    let live = true;
    core.request(EXTENSIONS_LIST).then(
      (r) => live && setList(r as ExtList),
      () => {},
    );
    return () => void (live = false);
  }, [core, session.machine]);
  if (session.machine || !list) return null;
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
      ? `${t('inspector.nOn', { n: mcpRows.length })} · ${t('inspector.nativeMcpInherited')}`
      : t('inspector.nativeMcpInherited')
    : t('inspector.nOn', { n: mcpRows.length });
  return (
    <Section id="tools" title={t('inspector.tools')} open={open} onToggle={setOpen}>
      <Acc id="skills" title={t('inspector.skills')} count={t('inspector.nOn', { n: skills.length })} rows={skills.map((i) => ({ key: i.id, name: i.name, tag: tag(i) }))} />
      {plugins.length > 0 && <Acc id="plugins" title={t('inspector.plugins')} count={t('inspector.nOn', { n: plugins.length })} rows={plugins.map((i) => ({ key: i.id, name: i.name, tag: tag(i) }))} />}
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
  const running = versionIn(session.agent_version);
  const next = versionIn(installed);
  if (!next || !running || !newer(next, running) || agentState(session) !== 'running') return null;
  return (
    <div className="insp-row insp-restart">
      <span className="insp-dim insp-grow">{t('inspector.restartToApply', { from: running, to: next })}</span>
      <button type="button" className="btn sm" onClick={() => void restartKeeping(core, session).catch(() => {})}>
        {t('inspector.restart')}
      </button>
    </div>
  );
}
