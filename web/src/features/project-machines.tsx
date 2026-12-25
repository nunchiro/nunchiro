// Settings > Projects, the one home of a project's folders on each machine and of `Runs on`. Machines shows only a
// read-only count. `Config.projects` stays the one store that grants a start in a folder: a found folder is never
// mapped until the owner presses `Use this folder`.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { busyRetry, type CoreClient, type FolderProbeResult } from '../api';
import { ErrorLine, rawError } from '../errors';
import type { T } from '../i18n';
import { machineOrder, multiMachine, readFleet, useFleet, type Fleet, type FleetMachine } from '../machines/fleet';
import { PLAIN } from '../plainText';
import { MACHINES_CHANGED_EVENT } from '../settings/shell/scope';
import { Reset, Row, Sec, Select } from '../settings/shell/Row';
import { countText } from '../settings/machines/Overview';
import { machineCall, policyCall, remoteCall } from '../machines/wire';
import { imeKey } from '../keys';

export type FolderState = 'ready' | 'found' | 'removed' | 'no_folder' | 'several' | 'different_repo' | 'read_only_link' | 'unchecked';
type Place = { runs_on?: string | null; default_machine?: string | null; needs?: string[] };

/** A project's folder on one machine, from the grant (`Config.projects`), the folder notes and a `Find folders` run. */
export function folderOf(m: FleetMachine, project: string, found?: string[]): { state: FolderState; path?: string; paths?: string[]; source?: string } {
  if (m.local) return { state: 'ready', path: project };
  if (m.readOnly) return { state: 'read_only_link' };
  const note = m.folders[project];
  if (m.projects[project]) return { state: 'ready', path: m.projects[project], source: note?.source };
  if (note?.source === 'excluded' || note?.state === 'removed') return { state: 'removed' };
  if (found?.length === 1) return { state: 'found', path: found[0] };
  if (found && found.length > 1) return { state: 'several', paths: found };
  if (note?.state === 'found' && note.path) return { state: 'found', path: note.path };
  if (note?.state === 'several') return { state: 'several' };
  if (note?.state === 'different_repo') return { state: 'different_repo', path: note.path ?? undefined };
  if (!m.online || note?.state === 'unchecked') return { state: 'unchecked' };
  return { state: 'no_folder' };
}
const TODO: FolderState[] = ['no_folder', 'several', 'different_repo', 'removed'];

/** The window's shared machine list (read on connect and on every machine change); this page reads it once itself only
 *  when the shared copy is not loaded yet. */
export function useFleetHere(core: CoreClient, t: T): Fleet | null {
  const shared = useFleet();
  const [own, setOwn] = useState<Fleet | null>(null);
  useEffect(() => {
    if (shared.loaded) return;
    let live = true;
    void readFleet(core, t('machinesAccess.thisMac')).then((f) => live && setOwn(f), () => {});
    return () => void (live = false);
  }, [core, t, shared.loaded]);
  return shared.loaded ? shared : own;
}

/** The all-projects view filter: `across [ All machines (N) ]`, in the shared machine order and words. */
export function AcrossFilter({ core, t, value, onChange }: { core: CoreClient; t: T; value: string; onChange: (id: string, m: FleetMachine | null) => void }) {
  const fleet = useFleetHere(core, t);
  if (!fleet || !multiMachine(fleet.machines)) return null;
  const list = machineOrder(fleet.machines);
  return (
    <label className="mach-across">
      <span>{t('machineUi.across')}</span>
      <select className="sinp" aria-label={t('machineUi.across')} value={value} onChange={(e) => onChange(e.target.value, list.find((m) => m.id === e.target.value) ?? null)}>
        <option value="">{t('machineUi.allMachines', { n: list.length })}</option>
        {list.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
      </select>
    </label>
  );
}

/** The "All projects" list's muted `Folders N of M`: machines with a Ready folder for the project, of the machines that
 *  can hold one (a `Read only` link holds none). It turns amber only when a machine has a folder it cannot use until
 *  the owner chooses (`Several found`, `Different repository`); a machine with no folder is simply not used. */
export function FoldersCount({ t, fleet, project }: { t: T; fleet: Fleet | null; project: string }) {
  if (!fleet || !multiMachine(fleet.machines)) return null;
  const rows = fleet.machines.filter((m) => !m.readOnly).map((m) => folderOf(m, project));
  const blocked = rows.some((f) => f.state === 'several' || f.state === 'different_repo');
  return (
    <span className={`pj-folders${blocked ? ' warn' : ''}`} data-folders-count={project}>
      {t('machineUi.folders')} {t('machineUi.countOf', { n: rows.filter((f) => f.state === 'ready').length, max: rows.length })}
    </span>
  );
}

export function FolderChip({ t, state }: { t: T; state: FolderState }) {
  const tone = state === 'ready' ? '' : state === 'found' ? ' acc' : TODO.includes(state) && state !== 'removed' ? ' warn' : ' mut';
  return <span className={`mach-chip${tone}`}>{t(`machineUi.folder.${state}`)}</span>;
}

/** One project's `Machines` section: `Runs on`, the `Folders` table with `Find folders`, and `Needs`. Absent with no
 *  linked machine. */
export function ProjectMachines({ core, t, project, home }: { core: CoreClient; t: T; project: string; home: ReactNode }) {
  const fleet = useFleetHere(core, t);
  const [place, setPlace] = useState<Place>({});
  const [found, setFound] = useState<Record<string, string[]>>({});
  const [finding, setFinding] = useState(false);
  const [choosing, setChoosing] = useState<{ alias: string; path: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [needsOpen, setNeedsOpen] = useState(false);
  const [need, setNeed] = useState('');
  const [tick, setTick] = useState(0);
  // Every read and every write takes a number; only the newest may set `place`. Without it a `task list` reply that
  // was already on its way overwrites the value a newer change just saved.
  const seq = useRef(0);
  useEffect(() => {
    let live = true;
    const n = ++seq.current;
    void busyRetry(() => machineCall(core, 'task', { operation: 'list', project, all: true })).then((r) => live && n === seq.current && setPlace((r as { place?: Place }).place ?? {}), () => {});
    return () => void (live = false);
  }, [core, project, tick]);
  if (!fleet || !multiMachine(fleet.machines)) return null;
  const list = machineOrder(fleet.machines);
  const writable = list.filter((m) => !m.local && !m.readOnly);
  /** `next`: the value shown at once (put back on an error). `fleet`: the change is a folder, so every machine list
   *  reads again; `Runs on` and `Needs` change only this project. */
  const run = async (req: () => Promise<unknown>, opts: { next?: Place; fleet?: boolean } = {}) => {
    const n = ++seq.current;
    const before = place;
    if (opts.next) setPlace(opts.next);
    setBusy(true);
    setError('');
    try {
      const r = (await req()) as { place?: Place };
      if (n === seq.current) {
        if (r?.place) setPlace(r.place);
        else setTick((k) => k + 1);
      }
      if (opts.fleet) window.dispatchEvent(new CustomEvent(MACHINES_CHANGED_EVENT));
      return true;
    } catch (e) {
      if (n === seq.current && opts.next) setPlace(before);
      setError(rawError(e as Error));
      return false;
    } finally {
      setBusy(false);
    }
  };
  const folderSet = (alias: string, remote_path: string | null) => run(() => policyCall(core, 'folder_set', { machine: alias, project, ...(remote_path ? { remote_path } : {}) }), { fleet: true });
  /** The place `task runs-on <v>` saves: `this`/`any` as `runs_on`, a machine as `default_machine`, `default` as neither. */
  const runsOnPlace = (v: string): Place => ({ ...place, runs_on: v === 'this' || v === 'any' ? v : null, default_machine: v === 'this' || v === 'any' || v === 'default' ? null : v });
  const setRunsOn = (v: string) => void run(() => machineCall(core, 'task', { operation: 'runs-on', project, text: v }), { next: runsOnPlace(v) });
  const runsOn = place.runs_on === 'this' || place.runs_on === 'any' ? place.runs_on : place.default_machine || 'default';
  const def = fleet.runsOn === 'any' ? t('machineUi.anyReady') : t('machinesAccess.thisMac');
  const pinned = writable.find((m) => m.alias === runsOn);
  const find = async () => {
    setFinding(true);
    setError('');
    try {
      const f = (await machineCall(core, 'project_folders')) as { origins?: Record<string, string> };
      const origin = f.origins?.[project];
      const next: Record<string, string[]> = {};
      if (origin)
        for (const m of writable.filter((x) => x.online)) {
          const r = (await remoteCall(core, m.alias!, 'folder_probe', { repos: [origin], hints: [] }).catch(() => null)) as { probe: FolderProbeResult } | null;
          if (r) next[m.alias!] = r.probe.matches[origin] ?? [];
        }
      setFound(next);
    } finally {
      setFinding(false);
    }
  };
  const rows = list.map((m) => ({ m, f: folderOf(m, project, m.alias ? found[m.alias] : undefined) }));
  const todo = rows.some((r) => TODO.includes(r.f.state));
  const needs = place.needs ?? [];
  const provides = [...new Set(list.flatMap((m) => m.health?.provides ?? []))];
  const saveNeeds = (next: string[]) => void run(() => machineCall(core, 'task', { operation: 'needs', project, text: next.join(',') }), { next: { ...place, needs: next } });
  return (
    <Sec id="h-pj-machines" title={t('page.machines')}>
      <Row
        setting="projects.runsOn"
        label={t('machineUi.runsOnProject')}
        desc={t('machineUi.runsOnHelp')}
        reset={<Reset t={t} label={t('machineUi.runsOnProject')} show={runsOn !== 'default'} run={() => setRunsOn('default')} />}
        extra={pinned && !pinned.online ? <p className="mach-help bad">{t('machineUi.pinnedOffline', { machine: pinned.name })}</p> : undefined}
        control={
          <Select label={t('machineUi.runsOnProject')} value={runsOn} disabled={busy} onChange={setRunsOn}>
            <option value="default">{t('machineUi.useDefault', { value: def })}</option>
            <option value="this">{t('machinesAccess.thisMac')}</option>
            <option value="any">{t('machineUi.anyReady')}</option>
            {writable.map((m) => {
              const ok = !!m.projects[project];
              return (
                <option key={m.id} value={m.alias!} disabled={!ok}>
                  {ok ? `${m.name} — ${countText(t, m)} · ${t(`machines.placement.${m.policy?.placement ?? 'normal'}`)}` : `${m.name} — ${t('machineUi.noFolderOn', { machine: m.alias! })}`}
                </option>
              );
            })}
          </Select>
        }
      />
      <div className="mach-folders">
        <div className="mach-fhead">
          <span className="mach-help">{t('machineUi.foldersHelp')}</span>
          <button type="button" className="btn" disabled={finding} onClick={() => void find()}>{finding ? t('machineUi.looking', { n: writable.filter((m) => m.online).length }) : t('machineUi.findFolders')}</button>
        </div>
        <table className="mach-ftable" aria-label={t('machineUi.folders')}>
          <tbody>
            {rows.map(({ m, f }) => (
              <tr key={m.id} aria-label={m.local ? t('machineUi.home') : m.name}>
                <th scope="row">{m.local ? t('machineUi.home') : m.name}</th>
                <td className={f.path ? 'mono' : 'mono mut'}>{f.paths ? f.paths.join(', ') : (f.path ?? '—')}</td>
                <td>
                  {f.state === 'ready' ? t('machineUi.folder.ready') : <FolderChip t={t} state={f.state} />}
                  {f.state === 'ready' && f.source === 'auto' && <small className="mach-quiet"> {t('machineUi.matchedAtLink')}</small>}
                </td>
                <td className="mach-facts">
                  {m.local && home}
                  {f.state === 'found' && <button type="button" className="btn" disabled={busy} onClick={() => void folderSet(m.alias!, f.path!)}>{t('machineUi.useFolder')}</button>}
                  {['no_folder', 'several', 'different_repo', 'removed'].includes(f.state) && <button type="button" className="btn" onClick={() => setChoosing({ alias: m.alias!, path: f.paths?.[0] ?? '' })}>{t('machineUi.choose')}</button>}
                  {f.state === 'ready' && !m.local && <>
                    <button type="button" className="btn" onClick={() => setChoosing({ alias: m.alias!, path: f.path ?? '' })}>{t('machineUi.editPath')}</button>
                    <button type="button" className="btn" disabled={busy} onClick={() => void folderSet(m.alias!, null)}>{t('machineUi.remove')}</button>
                  </>}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {choosing && (
          <form className="mach-choose" onKeyDown={(e) => imeKey(e) && (e.key === 'Escape' ? e.stopPropagation() : e.key === 'Enter' && e.preventDefault())} onSubmit={(e) => (e.preventDefault(), void folderSet(choosing.alias, choosing.path.trim()).then((ok) => ok && setChoosing(null)))}>
            <label>
              <span>{t('machineUi.chooseOn', { machine: choosing.alias })}</span>
              <input {...PLAIN} className="sinp mono" autoFocus aria-label={t('machineUi.folderPath')} placeholder="/path/to/project" value={choosing.path} onChange={(e) => setChoosing({ ...choosing, path: e.target.value })} />
            </label>
            <button type="submit" className="btn" disabled={busy || !choosing.path.trim()}>{t('machineUi.use')}</button>
            <button type="button" className="btn" onClick={() => setChoosing(null)}>{t('machines.cancel')}</button>
          </form>
        )}
        {todo && <p className="mach-help warn" role="note">{t('machineUi.noFolderWarn')}</p>}
        <ErrorLine t={t} error={error} className="err" />
      </div>
      <button type="button" className="mach-coll" aria-expanded={needsOpen} onClick={() => setNeedsOpen(!needsOpen)}>
        <span aria-hidden="true">{needsOpen ? '▾' : '▸'}</span>
        {t('machineUi.needs')}
        <em>{needs.length ? needs.join(' · ') : t('machineUi.none')}</em>
      </button>
      {needsOpen && (
        <div className="mach-cbody">
          <div className="mach-labels">
            {needs.map((n) => <span className="mach-lab" key={n}>{n}<button type="button" aria-label={t('machineUi.labelRemove', { label: n })} disabled={busy} onClick={() => saveNeeds(needs.filter((x) => x !== n))}>×</button></span>)}
            <input {...PLAIN} className="sinp" list="mach-provides" aria-label={t('machineUi.needNew')} placeholder="os:macos" value={need} onChange={(e) => setNeed(e.target.value)} onKeyDown={(e) => { if (imeKey(e)) return void (e.key === 'Escape' && e.stopPropagation()); if (e.key === 'Enter' && need.trim()) { e.preventDefault(); if (!needs.includes(need.trim())) saveNeeds([...needs, need.trim()]); setNeed(''); } }} />
            <datalist id="mach-provides">{provides.map((p) => <option key={p} value={p} />)}</datalist>
          </div>
          <p className="mach-help">{t('machineUi.needsHelp')}</p>
        </div>
      )}
    </Sec>
  );
}
