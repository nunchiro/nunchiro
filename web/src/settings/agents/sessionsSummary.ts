// The closed "Sessions you start" row of a project's page: what the project stores, in words. A stored value is always
// named, also one that the open rows cannot show, and "Same as all projects" is said only of values that were read.
import type { T } from '../../i18n';
import { efforts } from '../../picker/catalog';
import type { Read } from '../useFeatureSetting';
import { cleanDefaults, isOff, modelChoices, type AgentCli, type CustomModels, type ModelsOff, type Permission } from './newDefaults';

const AGENTS: [AgentCli, string][] = [
  ['claude', 'Claude'],
  ['codex', 'Codex'],
];
const MODE = { default: 'mode.manual', acceptEdits: 'mode.accept edits', plan: 'mode.plan' } as const satisfies Record<Permission, string>;
const isMap = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);
/** Every value in `raw` is also in `read`; an empty one is no value. */
const kept = (raw: unknown, read: unknown): boolean =>
  raw === undefined || raw === null || raw === '' || (typeof raw === 'object' ? Object.entries(raw).every(([k, v]) => kept(v, isMap(read) ? read[k] : undefined)) : raw === read);

/** `raw`: the stored value of `NEW_DEFAULTS`, before it is cleaned. */
export function sessionsSummary(t: T, { raw, read, project, agentsOff, modelsOff, custom }: { raw: unknown; read: Read; project: string; agentsOff: AgentCli[]; modelsOff: ModelsOff; custom: CustomModels }): string {
  if (read === 'loading') return t('mw.diff.loading');
  const projects = isMap(raw) ? raw.projects : raw;
  const stored = isMap(projects) ? projects[project] : projects;
  const mine = cleanDefaults(stored);
  const off = (yes: boolean, label: string) => (yes ? t('providers.offTag', { label }) : label);
  const parts = AGENTS.flatMap(([kind, agent]) => {
    const { model, effort } = mine[kind] ?? {};
    const level = effort && (efforts(kind, model ?? null).find((e) => e.value === effort)?.label ?? effort);
    const permission = kind === 'claude' && mine.permission; // from before the core held it; it still starts sessions
    const words = [
      model && off(isOff(modelsOff, kind, model), modelChoices(kind, custom).find((m) => m.value === model)?.label ?? model),
      level && (model ? level : `${t('agents.new.effort')} ${level}`),
      permission && `${t('agents.new.perm')} ${t(MODE[permission])}`,
    ].filter(Boolean);
    return words.length ? [`${off(agentsOff.includes(kind), agent)}: ${words.join(' · ')}`] : [];
  });
  if (!kept(stored, mine) || (read === 'failed' && !parts.length)) parts.push(t('projectsPage.sessionsUnread'));
  return parts.join(', ') || t('projectsPage.sessionsSame');
}
