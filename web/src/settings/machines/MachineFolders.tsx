// Phase 3 PR 3: a machine's project folders (settings.json `machines.<alias>.projects`, until now written by hand): each
// local project of the window's list mapped to a full folder on that machine. A session's own start there must name it.
import { PLAIN } from '../../plainText';
import { useScope } from '../shell/scope';
import type { T } from './MachineRow';

export type Pairs = [local: string, remote: string][];
/** The core's own rule (`check_machine_folders`): a full path with no `.`, `..`, empty part or trailing `/` but the root. */
export const plainPath = (p: string) => p === '/' || (p.startsWith('/') && p.length <= 4096 && !/[\u0000-\u001f\u007f]/.test(p) && p.slice(1).split('/').every((s) => s !== '' && s !== '.' && s !== '..'));
export const folderMap = (rows: Pairs) => Object.fromEntries(rows.map(([l, r]) => [l, r.trim()]));

/** The editing rows: a local project select and the folder on the machine, each removable; the window's projects only, which
 *  are the canonical paths the core compares with (a symlinked path would never match). */
export function FolderRows({ t, alias, projects, rows, onChange }: { t: T; alias: string; projects: string[]; rows: Pairs; onChange: (rows: Pairs) => void }) {
  const { nameOf } = useScope();
  const free = projects.filter((p) => !rows.some(([l]) => l === p));
  const set = (i: number, at: 0 | 1, v: string) => onChange(rows.map((row, j) => (j === i ? (at ? [row[0], v] : [v, row[1]]) : row)));
  if (!projects.length && !rows.length) return <p className="machine-hint">{t('machinesAccess.noProjects', { alias })}</p>;
  return <div className="machine-folders">
    {rows.map(([local, remote], i) => <div className="machine-folder" key={i}>
      <select className="sinp" aria-label={t('machinesAccess.folderLocal')} value={local} onChange={(e) => set(i, 0, e.target.value)}>{[local, ...free].map((p) => <option key={p} value={p}>{nameOf(p)}</option>)}</select>
      <input {...PLAIN} className="sinp mono" aria-label={t('machinesAccess.folderFor', { alias, project: nameOf(local) })} aria-invalid={remote.trim() !== '' && !plainPath(remote.trim())} value={remote} autoComplete="off" spellCheck={false} onChange={(e) => set(i, 1, e.target.value)} />
      <button type="button" className="machine-btn" aria-label={t('machinesAccess.folderRemove', { project: nameOf(local) })} onClick={() => onChange(rows.filter((_, j) => j !== i))}>×</button>
    </div>)}
    {free.length > 0 && <button type="button" className="machine-btn link" onClick={() => onChange([...rows, [free[0]!, '']])}>{t('machinesAccess.folderAdd')}</button>}
  </div>;
}
