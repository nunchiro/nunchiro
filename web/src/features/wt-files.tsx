// Ticket 253 (G22; needs 197), ticket 1040: Settings › Projects › a project › Worktrees. Per project: the paths a new worktree gets
// from the project root, each Link (the default: a secret then has one copy) or Copy, and an optional sparse checkout
// preset. Values are the core's (`features` key `worktree.shared`: project path -> { files, sparse }), checked when saved
// and applied at create by crates/nunchiro-core/src/worktree_shared.rs.
// Rows after Orca's WorktreeSymlinksSection.tsx (a path list with add and remove) and SparsePresetSettingsSection.tsx
// (folders per preset), MIT License, Copyright (c) 2026 Lovecast Inc.; shape only, no code fit (theirs are Radix
// popovers and a preset library).
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import { AddOne, PathChip } from '../settings/shell/AddOne';
import { Reset, Row, Seg } from '../settings/shell/Row';
import { useCoreFeature } from '../settings/useFeatureSetting';
import './wt-files.css';

export type Mode = 'link' | 'copy';
export type Shared = { files: { path: string; mode: Mode }[]; sparse: string[] };
export const KEY = 'worktree.shared';
const MAX = 32; // the core's per-project limit

/** Ticket 1040: the rows of the open project's page (features/projects.tsx); the project select of ticket 253 is gone. */
export function SharedFiles({ t, project }: { t: T; project: string }) {
  const [map, set, error, retry] = useCoreFeature<Record<string, Partial<Shared>>>(KEY, {});
  const v: Shared = { files: map[project]?.files ?? [], sparse: map[project]?.sparse ?? [] };
  const save = (next: Shared) => {
    const rest = { ...map };
    if (!next.files.length && !next.sparse.length) delete rest[project];
    else rest[project] = next;
    return set(Object.keys(rest).length ? rest : null);
  };
  const addFile = (path: string) => (v.files.some((f) => f.path === path) ? undefined : save({ ...v, files: [...v.files, { path, mode: 'link' }] }));
  const addFolder = (path: string) => (v.sparse.includes(path) ? undefined : save({ ...v, sparse: [...v.sparse, path] }));
  return (
    <>
      <Row
        top={v.files.length > 0}
        setting="worktree.shared.files"
        label={t('field.sharedFiles')}
        desc={t('wtFiles.filesDesc')}
        reset={<Reset t={t} label={t('field.sharedFiles')} show={v.files.length > 0} run={() => void save({ ...v, files: [] })} />}
        extra={
          <>
            <ErrorLine t={t} error={error} retry={retry} className="err" />
            {v.files.length > 0 && (
              <ul className="wtfiles" aria-label={t('field.sharedFiles')}>
                {v.files.map((f) => (
                  <li key={f.path} data-path={f.path}>
                    <span className="mono">{f.path}</span>
                    <Seg
                      name={`shared-mode-${f.path}`}
                      label={t('wtFiles.mode', { path: f.path })}
                      value={f.mode}
                      onChange={(mode) => void save({ ...v, files: v.files.map((x) => (x.path === f.path ? { ...x, mode } : x)) })}
                      options={[
                        ['link', t('wtFiles.link')],
                        ['copy', t('wtFiles.copy')],
                      ]}
                    />
                    <button type="button" className="btn" aria-label={t('wtFiles.remove', { path: f.path })} onClick={() => void save({ ...v, files: v.files.filter((x) => x.path !== f.path) })}>
                      ×
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </>
        }
        control={<AddOne label={t('wtFiles.file')} name={t('wtFiles.fileAdd')} field={t('wtFiles.addLabel')} placeholder=".env" disabled={v.files.length >= MAX} add={addFile} />}
      />
      <Row
        setting="worktree.shared.sparse"
        label={t('field.sparsePreset')}
        desc={t('wtFiles.sparseDesc')}
        reset={<Reset t={t} label={t('field.sparsePreset')} show={v.sparse.length > 0} run={() => void save({ ...v, sparse: [] })} />}
        control={
          <div className="place-paths">
            {v.sparse.map((p) => (
              <PathChip key={p} path={p} remove={t('wtFiles.remove', { path: p })} onRemove={() => void save({ ...v, sparse: v.sparse.filter((x) => x !== p) })} />
            ))}
            <AddOne label={t('wtFiles.folder')} name={t('wtFiles.folderAdd')} field={t('wtFiles.folderField')} placeholder="web" disabled={v.sparse.length >= MAX} add={addFolder} />
          </div>
        }
      />
    </>
  );
}
