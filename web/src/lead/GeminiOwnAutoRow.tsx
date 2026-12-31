// Settings > Projects > <project> > Lead and rules: per-project switch for Gemini workers' own Auto
// (`features["acp.own_auto"]`), shown only when Nunchiro's managed Antigravity runtime is installed and signed in.
import { useEffect, useState } from 'react';
import type { AcpRow, CoreClient } from '../api';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import { ensureCheck, useAcpSigns } from '../settings/accounts/acpSignIn';
import { PINNED_ACP } from '../settings/accounts/providers';
import { Reset, Row, Switch } from '../settings/shell/Row';
import { useCoreFeature } from '../settings/useFeatureSetting';
import type { Session } from '../types';

export const OWN_AUTO_KEY = 'acp.own_auto';

function GeminiOwnAutoControl({ core, t, project }: { core: CoreClient; t: T; project: string }) {
  const [map, set, error, retry, read] = useCoreFeature<Record<string, boolean>>(OWN_AUTO_KEY, {}, core);
  const checked = map[project] === true;
  const label = t('lead.rules.geminiAuto');

  const save = (on: boolean) => {
    if (!read) return;
    const { [project]: _, ...others } = map;
    const next = on ? { ...others, [project]: true } : others;
    void set(Object.keys(next).length ? next : null);
  };

  return (
    <Row
      setting="projects.geminiOwnAuto"
      label={label}
      desc={t('lead.rules.geminiAutoDesc')}
      reset={read && checked ? <Reset t={t} label={label} show={checked} run={() => save(false)} /> : undefined}
      extra={<ErrorLine t={t} error={error} retry={retry} className="err" />}
      control={read ? <Switch label={label} checked={checked} onChange={save} /> : null}
    />
  );
}

export function GeminiOwnAutoRow({ core, t, project, sessions }: { core: CoreClient; t: T; project: string; sessions: Session[] }) {
  const [agy, setAgy] = useState<AcpRow | null>(null);
  useEffect(() => {
    let live = true;
    void Promise.all([core.acpAgents(), core.agentUpdates()]).then(
      ([{ acp }, { rows }]) => {
        if (!live) return;
        const row = acp.find((r) => r.name === PINNED_ACP && r.state === 'approved' && !r.refused);
        const rt = rows.find((r) => r.tool === 'antigravity_runtime');
        const managed = !!row && !!rt?.installed && !!rt.path && (row.command === rt.path || row.found_path === rt.path);
        if (!managed) return setAgy(null);
        setAgy(row);
        ensureCheck(core, row);
      },
      () => live && setAgy(null),
    );
    return () => void (live = false);
  }, [core]);
  const signs = useAcpSigns([PINNED_ACP]);
  // The core asks only for the repository: a worktree has no choice of its own.
  const linked = sessions.some((s) => !s.machine && s.project === project && !!s.repo && s.repo !== project);
  if (!agy || signs[PINNED_ACP] !== true || linked) return null;
  return <GeminiOwnAutoControl core={core} t={t} project={project} />;
}
