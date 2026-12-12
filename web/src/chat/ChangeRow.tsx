// One row in the chat changed-files card: honest Open gating on real file status, direct Turn-files Diff focus,
// and honest Gitignored / outside-folder labeling without leaking blank panes.
import { useEffect, useState, type ReactNode } from 'react';
import { ProblemChip, targetOf } from '../artifacts/Card';
import { isPathIgnored, type ArtifactData, type Target } from '../artifacts/host';
import { select } from '../artifacts/store';
import { loadContent, useWatched } from '../artifacts/watch';
import { openDiff } from '../diff/Diff';
import type { T } from '../i18n';
import type { Session } from '../types';
import { sessionPath } from './pending';

function useIgnored(root: string | null, rel: string | null, machine?: string): boolean {
  const [ignored, setIgnored] = useState(false);
  useEffect(() => {
    if (!root || !rel) return void setIgnored(false);
    let live = true;
    void isPathIgnored(root, rel, machine).then((v) => live && setIgnored(v));
    return () => {
      live = false;
    };
  }, [root, rel, machine]);
  return ignored;
}

function ChangeArtifactOpen({ session, target, outside, t }: { session: string; target: Target; outside: boolean; t: T }) {
  const w = useWatched(target, loadContent, !outside);
  if (outside) return <ProblemChip t={target} why="outside" />;
  if (w.status === 'ready') {
    return (
      <button type="button" className="af-chip open" onClick={() => select(session, target)}>
        {t('mw.open')}
      </button>
    );
  }
  if (w.status === 'loading') {
    return (
      <button
        type="button"
        className="af-chip open"
        onClick={() => {
          void loadContent(target)
            .then(() => select(session, target))
            .catch(() => {});
        }}
      >
        {t('mw.open')}
      </button>
    );
  }
  return <ProblemChip t={target} why={w.status} />;
}

export function ChangeFileRow({
  file,
  session,
  turn,
  t,
  filePath,
  nums,
}: {
  file: { path: string; added: number; removed: number; artifact?: ArtifactData };
  session: Session | null;
  turn?: string[];
  t: T;
  filePath: ReactNode;
  nums: ReactNode;
}) {
  const rel = session ? sessionPath(file.path, session.cwd) : null;
  const outside = !!session && rel === null;
  const ignored = useIgnored(session?.id ?? null, rel, session?.machine);
  const hasArtifact = !!(file.artifact && session);
  const hasTrailing = hasArtifact || outside || ignored;
  const target = hasArtifact ? targetOf(session!.id, file.artifact!) : null;
  const cls = [hasTrailing ? 'art' : '', outside ? 'out' : ''].filter(Boolean).join(' ') || undefined;

  return (
    <li className={cls} data-outside={outside ? '' : undefined} data-ignored={ignored ? '' : undefined}>
      <button
        type="button"
        className="frow"
        data-path={file.path}
        aria-disabled={outside ? 'true' : undefined}
        data-tip={outside ? t('leftovers.card.text.outside') : undefined}
        onClick={() => !outside && openDiff(rel ?? undefined, turn ? 'turn' : undefined, turn)}
      >
        {filePath}
        {!hasTrailing && <span className="n">{nums}</span>}
      </button>
      {hasTrailing && (
        <span className="ch-meta">
          {ignored && (
            <span className="ch-chip" data-kind="ignored" title="Gitignored — inside the session folder, not tracked by git">
              Gitignored
            </span>
          )}
          {outside && !target && (
            <span className="ch-chip" data-kind="outside" title={t('leftovers.card.text.outside')}>
              {t('leftovers.card.outside')}
            </span>
          )}
          {target && session && <ChangeArtifactOpen session={session.id} target={target} outside={outside} t={t} />}
          <span className="n">{nums}</span>
        </span>
      )}
    </li>
  );
}
