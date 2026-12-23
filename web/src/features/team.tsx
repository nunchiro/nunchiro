// Settings > Staffing (page id `team`): project rules (how each project's lead works) and the way to levels / worker models.
// Bots themselves live in the Bots view (bots/BotsView.tsx); the shared level/model form controls
// exported below (`Draft`, `draftOf`, `saveOp`, `UpTo`, `LevelRule`, `LevelTable`, `MatePicks`)
// are reused by the Bots view, New bot dialog, and Leader dialog.
import { AutoAccounts } from './AutoAccounts';
import { StylePresets } from './SkillLibrary';
import { Fragment, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import type { AcpRow } from '../api';
import { ErrorLine } from '../errors';
import { Icon } from '../icons/Icon';
import { TABLES } from '../i18n';
import { efforts, type Option } from '../picker/catalog';
import { isOff, modelChoices, MODELS_OFF, useCustomModels } from '../settings/agents/newDefaults';
import { useCoreFeature, useFeatureSetting } from '../settings/useFeatureSetting';
import { Reset, Row, Sec, SecReset, Seg, Select, Why } from '../settings/shell/Row';
import { PageActions, PageSummary } from '../settings/shell/PageActions';
import { useScope } from '../settings/shell/scope';
import { agentKey, Bars, barsText, defaultPair, LEVELS, LEVELS_KEY, LevelMark, RuleText, isLevel, levelWord, oneLevel, samePair, setLevelTable, slotPair, slotText, useLevels, type Level, type LevelTable as Table, type Pair } from '../lead/level';
import { basename } from '../tree';
import { useTeam, type Teammate } from '../lead/lead';
import { PLACE_FIELD, PlaceSection } from '../lead/place';
import type { Place } from '../lead/tasks';
import { registerSettingsPage, type PageContext } from './registry';
import { OpenBots } from '../bots/BotsMoved'; // ticket 1168
import { LEVELS_FOLD, openBots } from '../bots/bots';
import './team.css';

const PAGE = 'team';
// Ticket 994: `acp` with `agent`, the ACP agent's name in agents.toml.
type Kind = 'claude' | 'codex' | 'acp';
const KINDS: ['claude' | 'codex', string][] = [
  ['claude', 'Claude'],
  ['codex', 'Codex'],
];
// `model` and `effort`: '' is the agent's default. Ticket 990: `lead` leads its place (at most one; a second moves the role).
// Ticket 992: `level` '' is Auto (`levelMax` '' no limit), else pinned; a `model` makes it a custom model, with no levels.
export type Draft = { id?: string; name: string; job: string; kind: Kind; agent?: string; project: string; model: string; effort: string; lead: boolean; level?: '' | Level; levelMax?: '' | Level; privateReach?: boolean };
export const draftOf = (m: Teammate, privateReach?: boolean): Draft => ({ id: m.id, name: m.name, job: m.job, kind: m.kind, agent: m.agent ?? '', project: m.project ?? '', model: m.model ?? '', effort: m.effort ?? '', lead: !!m.lead, level: isLevel(m.level) ? m.level : '', levelMax: isLevel(m.level_max) ? m.level_max : '', ...(privateReach !== undefined ? { privateReach } : {}) });
/** The `team_save` op of a draft. */
export const saveOp = ({ id, name, job, kind, agent, project, model, effort, lead, level, levelMax, privateReach }: Draft) => ({ op: 'team_save', ...(id ? { id } : {}), name, job, kind, ...(kind === 'acp' && agent ? { agent } : {}), ...(project ? { project } : {}), ...(model ? { model } : {}), ...(effort ? { effort } : {}), ...(lead ? { lead } : {}), ...(level && !model ? { level } : {}), ...(!level && levelMax && !model ? { level_max: levelMax } : {}), ...(privateReach !== undefined ? { private_reach: privateReach } : {}) });
/** The draft's rule as a teammate's (`RuleText`, `ownLevel`). */
const ruled = (d: Pick<Draft, 'kind' | 'agent' | 'model' | 'effort' | 'level' | 'levelMax' | 'lead'>) => ({ kind: d.kind, agent: d.agent, model: d.model, effort: d.effort, level: d.level, level_max: d.levelMax, lead: d.lead });

/** What a field means, behind a small "i": the app's tooltip on hover and on keyboard focus, and the button's own
 *  description for a screen reader. Never inside a <label> (a button there takes the label from its control). */
function Info({ t, label, text }: { t: PageContext['t']; label: string; text: string }) {
  return (
    <button type="button" className="team-info" aria-label={t('team.about', { label })} aria-description={text} data-tip={text}>
      <Icon name="info" size={12} />
    </button>
  );
}
/** A form field whose caption carries an Info: the control names itself (aria-label), as the Schedules form's fields. */
const Field = ({ caption, info, children }: { caption: string; info?: ReactNode; children: ReactNode }) => (
  <div className="team-f">
    <span className="team-k">
      <span aria-hidden>{caption}</span>
      {info}
    </span>
    {children}
  </div>
);

function TeamPage({ core, t, projects, homes, sessions }: Pick<PageContext, 'core' | 't' | 'projects' | 'homes' | 'sessions'>) {
  const { project: scopeProject } = useScope();
  const [placeSum, setPlaceSum] = useState<{ project: string; place: Place } | null>(null); // ticket 1099
  const team = useTeam(core, true);
  return (
    <div className="ssec-group">
      <PageActions>
        <OpenBots t={t} />
      </PageActions>
      <PageSummary parts={[[t('summary.teammates'), team.teammates.length], ...(placeSum ? ([[basename(placeSum.project), t(`lead.way.${placeSum.place.way}`)]] as [string, string | number][]) : [])]} />
      {/* Project rules: how each project's lead works. */}
      <PlaceSection core={core} t={t} projects={projects} homes={homes} sessions={sessions ?? []} onSummary={setPlaceSum} />
      <AutoAccounts core={core} t={t} />
      <StylePresets core={core} t={t} project={scopeProject || placeSum?.project || projects[0]} />
      {/* The level table and Worker models are in the Bots view (Models and limits): one line that goes there. */}
      <Sec id="h-workers" className="team-workers" title={t('settings.team.workersBots')} scopeTag={scopeProject ? t('shell.scope.all') : undefined}>
        <Row
          setting="levels"
          label={t('level.table')}
          control={
            <button type="button" className="btn" data-setting="levels" data-open-levels title={t('bots.levelsMoved')} aria-label={t('bots.levelsMoved')} onClick={() => openBots(LEVELS_FOLD)}>
              {t('bots.open')}
            </button>
          }
        />
      </Sec>
    </div>
  );
}

/** Auto's upper limit ("Up to"). Its own component since ticket 1168: a bot's page shows it too (bots/BotsView.tsx). */
export function UpTo({ t, table, draft, setDraft }: { t: PageContext['t']; table: Table; draft: Draft; setDraft: (d: Draft) => void }) {
  if (draft.model || draft.level || draft.lead || oneLevel(table, agentKey(draft.kind, draft.agent))) return null;
  return (
    <Field caption={t('level.upTo')}>
      <Select label={t('level.upTo')} value={draft.levelMax ?? ''} onChange={(v) => setDraft({ ...draft, levelMax: isLevel(v) ? v : '' })}>
        <option value="">{t('level.noLimit')}</option>
        {LEVELS.map((l) => (
          <option key={l} value={l}>
            {barsText(l)} {slotText(t, table, draft, l)}
          </option>
        ))}
      </Select>
    </Field>
  );
}

/** Ticket 992: the level rule, one choice: Auto or a fixed level, each level as the model and effort it starts for this
 *  teammate's agent (ticket 994). A custom model leaves it off, and says so on its own line (the kit's Why, ticket 475:
 *  why a control cannot work is never only a tooltip). Auto's "Up to" is under Advanced. No choice, and the rule as
 *  text, for a lead (its seat keeps its own level: no task's level replaces the conversation the user talks to) and for
 *  an agent whose levels are all the same. */
export function LevelRule({ t, table, draft, setDraft }: { t: PageContext['t']; table: Table; draft: Draft; setDraft: (d: Draft) => void }) {
  const off = !!draft.model;
  const one = oneLevel(table, agentKey(draft.kind, draft.agent));
  // The choices are one line while they fit the form, else a column (team.css): measured as a line, after every render
  // (the agent, the table and so the pairs change) and when the form's width changes.
  const box = useRef<HTMLDivElement>(null);
  const lay = () => {
    const seg = box.current?.querySelector<HTMLElement>('.sseg');
    if (!box.current || !seg) return;
    delete box.current.dataset.col;
    if (seg.scrollWidth > seg.clientWidth) box.current.dataset.col = '';
  };
  useLayoutEffect(lay);
  useEffect(() => {
    if (!box.current || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(lay);
    ro.observe(box.current);
    return () => ro.disconnect();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const caption = (
    <span className="team-k">
      <span aria-hidden>{t('level.rule')}</span>
      <Info t={t} label={t('level.rule')} text={t('level.ruleTip')} />
    </span>
  );
  if (!off && (draft.lead || one))
    return (
      <div className="team-f team-level" role="group" aria-label={t('level.rule')}>
        {caption}
        <span className="team-rule" data-rule>
          <RuleText t={t} table={table} m={ruled(draft)} own />
        </span>
        <small className="team-rulewhy">{t(one ? 'level.same' : 'level.leadKeeps')}</small>
      </div>
    );
  return (
    <div ref={box} className="team-f team-level" role="group" aria-label={t('level.rule')} aria-disabled={off || undefined} aria-describedby={off ? 'why-team-level' : undefined} data-off={off || undefined}>
      {caption}
      <Seg<'auto' | Level> name={`team-level-${draft.id ?? 'new'}`} label={t('level.rule')} value={off ? null : draft.level || 'auto'} options={[['auto', t('level.auto')], ...LEVELS.map((l): [Level, ReactNode] => [l, <LevelMark key={l} t={t} level={l} text={slotText(t, table, draft, l)} />])]} onChange={(v) => setDraft({ ...draft, level: v === 'auto' ? '' : v })} />
      {off && <Why id="why-team-level" reason={t('level.customOn')} />}
    </div>
  );
}

/** Ticket 992: Settings > Team > Levels, the model and effort each level starts with. Ticket 993: at rest one line of
 *  what is stored ("▂ Haiku · ▂▄ Sonnet · ▂▄▆ Opus"; Claude's, and another agent's once it is changed); Edit opens the
 *  table. Ticket 994: a row per agent the user has (Claude, Codex, each ACP agent Providers lists), a column per level;
 *  a cell is that agent's own model and, where it has them, effort (the Team form's pickers; the core checks Claude's
 *  and Codex's cells as a session start checks `--model` and `--effort`, and asks an ACP agent only for what it lists).
 *  A row whose three levels are the same says so. A changed row has the kit's row reset, the card its "Reset to
 *  defaults" (tickets 311, 453), so nothing here is a disabled button. */
export function LevelTable({ t, core, agents }: { t: PageContext['t']; core: PageContext['core']; agents: AcpRow[] }) {
  const [table, set, error, retry, , change] = useCoreFeature<Table>(LEVELS_KEY, {});
  const [open, setOpen] = useState(false);
  // The rows, chips and menus of the window follow the table at once (not the empty one this starts with, before the
  // core's answer: the window already has the stored table).
  const unread = useRef(true);
  useEffect(() => (unread.current ? void (unread.current = false) : setLevelTable(table)), [table]);
  const rows: { key: string; kind: Kind; agent?: string; name: string }[] = [...KINDS.map(([kind, name]) => ({ key: kind, kind, name })), ...agents.map((r) => ({ key: agentKey('acp', r.name), kind: 'acp' as const, agent: r.name, name: r.label }))];
  const changed = (key: string) => LEVELS.some((l) => !samePair(slotPair(table, key, l), defaultPair(key, l)));
  // `table` is the last edit until the core answers it (useCoreFeature), so two quick picks both land. Only what
  // differs from the defaults is stored: a table with nothing left is removed.
  const write = (next: Table) => {
    const kept = Object.entries(next).flatMap(([key, levels]) => {
      const cells = Object.entries(levels ?? {}).filter(([l, cell]) => !samePair(cell ?? {}, defaultPair(key, l as Level)));
      return cells.length ? [[key, Object.fromEntries(cells)] as const] : [];
    });
    void set(kept.length ? (Object.fromEntries(kept) as Table) : null);
  };
  const put = (key: string, l: Level, c: Pair) => write({ ...table, [key]: { ...table[key], [l]: { ...(c.model ? { model: c.model } : {}), ...(c.effort ? { effort: c.effort } : {}) } } });
  const lines = rows.filter((r) => r.key === 'claude' || changed(r.key));
  return (
    <>
    <Sec id="h-levels" title={t('level.table')} action={open && <SecReset t={t} section={t('level.table')} show={rows.some((r) => changed(r.key))} run={() => change(null)} />}>
      <ErrorLine t={t} error={error} retry={retry} />
      <Row
        setting="levels"
        className="team-lvline"
        // The "i" starts the line: its tooltip opens over the line's own words, clear of the Edit button (look C S3).
        icon={<Info t={t} label={t('level.table')} text={t('level.tableNote')} />}
        label={
          <span className="team-lvsum">
            {lines.map((r) => (
              <span key={r.key} className="team-lvl" data-agent={r.key}>
                {lines.length > 1 && <span className="team-lvagent">{r.name} </span>}
                {/* Look 1117 v10 (C6): an agent whose levels are all the same says its one choice once, not "Default Default Default". */}
                {oneLevel(table, r.key) ? (
                  <span title={t('level.same')}>{slotText(t, table, r, 'light')} </span>
                ) : (
                  LEVELS.map((l) => (
                    <Fragment key={l}>
                      <LevelMark t={t} level={l} text={slotText(t, table, r, l)} />{' '}
                    </Fragment>
                  ))
                )}
              </span>
            ))}
          </span>
        }
        control={
          <button type="button" className="btn" data-setting="levels" aria-expanded={open} aria-label={open ? undefined : t('team.editOf', { name: t('level.table') })} onClick={() => setOpen(!open)}>
            {open ? t('level.done') : t('team.edit')}
          </button>
        }
      />
      {open && (
        <div className="srow team-lvrow team-lvhead" aria-hidden>
          <div className="slab" />
          <div className="sctl">
            <div className="team-lvcells">
              <span />
              {LEVELS.map((l) => (
                <span key={l} className="team-lvcap">
                  <Bars t={t} level={l} /> {levelWord(t, l)}
                </span>
              ))}
            </div>
          </div>
        </div>
      )}
      {open &&
        rows.map((r) => (
          <Row
            key={r.key}
            setting={`level:${r.key}`}
            className="team-lvrow"
            top
            label={r.name}
            desc={oneLevel(table, r.key) ? t('level.same') : undefined}
            reset={<Reset t={t} label={r.name} show={changed(r.key)} run={() => write(Object.fromEntries(Object.entries(table).filter(([key]) => key !== r.key)))} />}
            control={
              <div className="team-lvcells">
                {/* A line of models, then a line of efforts for an agent that has any (or has one stored). */}
                {(['model', 'effort'] as const)
                  .filter((only) => only === 'model' || r.kind !== 'acp' || !!agents.find((a) => a.name === r.agent)?.efforts?.length || LEVELS.some((l) => slotPair(table, r.key, l).effort))
                  .map((only) => {
                    const caption = only === 'model' ? t('providers.modelOne') : t('agents.new.effort');
                    return (
                      <Fragment key={only}>
                        <span className="team-lvk" aria-hidden>
                          {caption}
                        </span>
                        {LEVELS.map((l) => (
                          <MatePicks key={l} t={t} core={core} part="model" only={only} draft={{ kind: r.kind, agent: r.agent, model: slotPair(table, r.key, l).model ?? '', effort: slotPair(table, r.key, l).effort ?? '' }} setDraft={(d) => put(r.key, l, d)} named={`${levelWord(t, l)}, ${r.name} ${caption}`} />
                        ))}
                      </Fragment>
                    );
                  })}
              </div>
            }
          />
        ))}
    </Sec>
    <WorkerModels t={t} table={table} />
    </>
  );
}

/** Ticket 1055: Settings > Team > Worker models, the level rule of every Builder and Reviewer seat (the teammate rule
 *  reused: `level` fixes the seat, `level_max` clamps what the lead asks). The lead's own seat never reads it. Each
 *  option is the slot's real model and effort (ticket 994) on Claude's row, the agent the default roles run.
 *  shortcut: Claude's row only; draw the row of each role's agent when roles run another agent by default. */
const WORKERS_KEY = 'team.workers'; // team.rs WORKERS_KEY
function WorkerModelRows({ t, table }: { t: PageContext['t']; table: Table }) {
  const [rule, set, error, retry] = useCoreFeature<{ level?: Level; level_max?: Level }>(WORKERS_KEY, {});
  const put = (k: 'level' | 'level_max', v: string) => {
    const next = { ...rule, [k]: isLevel(v) ? v : undefined };
    void set(next.level || next.level_max ? next : null);
  };
  const options = LEVELS.map((l) => (
    <option key={l} value={l}>
      {barsText(l)} {slotText(t, table, { kind: 'claude' }, l)}
    </option>
  ));
  return (
    <>
      <ErrorLine t={t} error={error} retry={retry} />
      <Row
        setting="workers-level"
        icon={<Info t={t} label={t('level.workers')} text={t('level.workersNote')} />}
        label={t('level.workersOn')}
        reset={<Reset t={t} label={t('level.workersOn')} show={!!rule.level} run={() => put('level', '')} />}
        control={
          <Select label={t('level.workersOn')} value={rule.level ?? ''} onChange={(v) => put('level', v)}>
            <option value="">{t('level.leadPicks')}</option>
            {options}
          </Select>
        }
      />
      <Row
        setting="workers-max"
        label={t('level.workersMax')}
        reset={<Reset t={t} label={t('level.workersMax')} show={!!rule.level_max} run={() => put('level_max', '')} />}
        control={
          <Select label={t('level.workersMax')} value={rule.level_max ?? ''} onChange={(v) => put('level_max', v)}>
            <option value="">{t('level.none')}</option>
            {options}
          </Select>
        }
      />
    </>
  );
}
function WorkerModels({ t, table }: { t: PageContext['t']; table: Table }) {
  return (
    <Sec id="h-workers" title={t('level.workers')}>
      <WorkerModelRows t={t} table={table} />
    </Sec>
  );
}
export function MatePicks<D extends Pick<Draft, 'kind' | 'agent' | 'model' | 'effort'>>({ t, core, draft, setDraft, part, only, named, info }: { t: PageContext['t']; core: PageContext['core']; draft: D; setDraft: (d: D) => void; part?: 'agent' | 'model'; only?: 'model' | 'effort'; named?: string; info?: ReactNode }) {
  const custom = useCustomModels(core);
  const [off] = useFeatureSetting(MODELS_OFF);
  const { agents: listed } = useLevels(core, true);
  const cap = (k: string) => named ?? k;
  const acp = draft.kind === 'acp' ? listed.find((r) => r.name === draft.agent) : undefined;
  const withStored = (list: Option[], stored: string) => (stored && !list.some((o) => o.value === stored) ? [...list, { value: stored, label: stored }] : list);
  const modelList = withStored(draft.kind === 'acp' ? (acp?.models ?? []) : modelChoices(draft.kind, custom).filter((o) => o.value !== null), draft.model);
  const effortsOf = (model: string) => (draft.kind === 'acp' ? (acp?.efforts ?? []) : efforts(draft.kind, model || null).filter((o) => o.value !== null));
  const effortList = withStored(effortsOf(draft.model), draft.effort);
  // An agent the teammate already runs stays in the list, also once it is no longer approved.
  const approved = listed.filter((r) => r.state === 'approved' || (draft.kind === 'acp' && r.name === draft.agent));
  const agents = (
    <Select
      label={t('team.agent')}
      value={agentKey(draft.kind, draft.agent)}
      onChange={(key) => setDraft({ ...draft, ...(key.startsWith('acp:') ? { kind: 'acp', agent: key.slice(4) } : { kind: key as Kind, agent: '' }), model: '', effort: '' })}
    >
      {KINDS.map(([v, name]) => (
        <option key={v} value={v}>
          {name}
        </option>
      ))}
      {approved.map((r) => (
        <option key={r.name} value={agentKey('acp', r.name)}>
          {r.label}
        </option>
      ))}
      {draft.kind === 'acp' && !approved.some((r) => r.name === draft.agent) && <option value={agentKey('acp', draft.agent)}>{draft.agent}</option>}
    </Select>
  );
  return (
    <>
      {part !== 'model' &&
        (info ? (
          <Field caption={t('team.agent')} info={info}>
            {agents}
          </Field>
        ) : (
          <label>
            <span>{t('team.agent')}</span>
            {agents}
          </label>
        ))}
      {part !== 'agent' && (
      <>
      {only !== 'effort' && (
      <label>
        {!named && <span>{t('providers.modelOne')}</span>}
        {/* An effort the new model does not have goes back to the default. */}
        <Select label={cap(t('providers.modelOne'))} value={draft.model} onChange={(model) => setDraft({ ...draft, model, effort: effortsOf(model).some((e) => e.value === draft.effort) ? draft.effort : '' })}>
          <option value="">{t('providers.default')}</option>
          {/* As Providers: a model turned off is not offered, except the one this teammate already has. */}
          {modelList
            .filter((o) => !isOff(off, draft.kind, o.value, draft.agent) || o.value === draft.model)
            .map((o) => (
              <option key={o.value} value={o.value!}>
                {o.label}
              </option>
            ))}
        </Select>
      </label>
      )}
      {only !== 'model' && effortList.length > 0 && (
      <label>
        {!named && <span>{t('agents.new.effort')}</span>}
        <Select label={cap(t('agents.new.effort'))} value={draft.effort} onChange={(effort) => setDraft({ ...draft, effort })}>
          <option value="">{t('providers.default')}</option>
          {effortList.map((o) => (
            <option key={o.value} value={o.value!}>
              {o.label}
            </option>
          ))}
        </Select>
      </label>
      )}
      </>
      )}
    </>
  );
}

const word = (key: 'team.title' | 'team.desc') => {
  const lang = document.documentElement.lang as keyof typeof TABLES;
  return TABLES[lang]?.[key] ?? TABLES.en[key] ?? 'Staffing';
};
registerSettingsPage({
  id: PAGE,
  get title() {
    return word('team.title');
  },
  get description() {
    return word('team.desc');
  },
  group: 'agents',
  order: 5,
  fields: [
    { key: PLACE_FIELD, at: '[data-setting="place"]' },
    { key: 'levels', at: '[data-setting="levels"]' },
  ],
  render: (ctx) => <TeamPage core={ctx.core} t={ctx.t} projects={ctx.projects} homes={ctx.homes} sessions={ctx.sessions} />,
});
