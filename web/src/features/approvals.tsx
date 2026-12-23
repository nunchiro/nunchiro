// Settings > Permissions & Approvals (SET-PARITY-01): the synced Allow Full access switch, Pause everything, the Mac's
// hold time and the chief's section, which took the Assistants rail row. That section (mockup
// docs/design/home-chief-of-staff-1120.html frame 5) picks the Home seat's mode (`home.chief_mode`, absent = Ask) and says
// what is fixed; the limits are the core's launch flags and hook (crates/nunchiro-core/src/home_lock.rs), not words in the
// brief. Owner decision B (2026-11-20): a fourth mode lets shell commands run without asking, with its warning line. The
// chief's name and role title are changed on its Bot page (bots/ChiefName.tsx); the heading here is that title.
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { TABLES } from '../i18n';
import type { CoreClient } from '../api';
import { ErrorLine, rawError, tipError } from '../errors';
import { leadOf, type Team } from '../lead/lead';
import { openSchedules } from '../schedule/schedules';
import { readPermissions } from '../settings/agents/newDefaults';
import { Reset, Row, Sec, Seg, Switch, WhyFix } from '../settings/shell/Row';
import { PageActions, PageSummary } from '../settings/shell/PageActions';
import { useCoreFeature } from '../settings/useFeatureSetting';
import { registerSettingsPage, type PageContext } from './registry';
import { OpenBots } from '../bots/BotsMoved';
import { askNewBot, openBots } from '../bots/bots';
import { ChiefTitlePick } from '../bots/ChiefRole';
import { useChiefTitle } from '../bots/chiefTitle';
import { PauseRow } from '../settings/approvals/PauseRow';
import { MacApps } from '../settings/approvals/MacApps';
import { ReachOffRow } from '../settings/approvals/ReachOffRow';

const PAGE = 'approvals';
type Mode = 'ask' | 'accept-edits' | 'full-access' | 'full-access-shell';
const MODES: string[] = ['ask', 'accept-edits', 'full-access', 'full-access-shell'];

/** `Allow Full access` as the core judges it (`agent_permission_get`: the stored value, else the value an older build
 *  kept with the machines); null until read. A write goes through `features` and the answer is read back. */
function useAllowFull(core: CoreClient) {
  const [on, setOn] = useState<boolean | null>(null);
  const [readError, setReadError] = useState('');
  // A read that answers after the page closed changes nothing.
  const live = useRef(true);
  const load = useCallback(
    () =>
      readPermissions<{ allow_full_access?: boolean }>(core).then(
        (r) => live.current && (setOn(r.allow_full_access !== false), setReadError('')),
        (e) => live.current && setReadError(rawError(e)),
      ),
    [core],
  );
  useEffect(() => {
    live.current = true;
    void load();
    return () => void (live.current = false);
  }, [load]);
  const [, store, writeError, reread] = useCoreFeature<boolean>('permissions.allow_full_access', true);
  const set = (v: boolean) => void store(v).then(load);
  return { on, set, error: writeError || readError, retry: on === null || reread ? () => (void load(), reread?.()) : undefined };
}

function ApprovalsPage({ core, t, closeSettings, sessions }: Pick<PageContext, 'core' | 't' | 'closeSettings' | 'sessions'>) {
  const [mode, setMode, error, modeRetry, modeRead] = useCoreFeature<string>('home.chief_mode', 'ask');
  const [legacyConnectorsOff, setLegacyConnectorsOff, legacyConnectorsErr, legacyConnectorsRetry] = useCoreFeature<boolean>('home.connectors_off', false);
  const full = useAllowFull(core);
  const allowFull = full.on !== false;
  const [team, setTeam] = useState<Team | null>(null);
  const [teamError, setTeamError] = useState('');
  const loadTeam = useCallback(() => {
    setTeamError('');
    let live = true;
    void core.request({ op: 'team_list' }).then(
      (r) => live && (setTeam(r as Team), setTeamError('')),
      (e) => live && (setTeam(null), setTeamError(rawError(e))),
    );
    return () => void (live = false);
  }, [core]);
  useEffect(() => loadTeam(), [loadTeam]);
  const lead = team && leadOf(team, '');
  // The lock is keyed on Claude seats in v1 (check SHOULD): a Codex or ACP lead gets no lock, so the rows say so.
  const claude = !lead || lead.kind === 'claude';
  const names: Record<Mode, string> = { ask: t('agents.new.permAsk'), 'accept-edits': t('agents.new.permEdits'), 'full-access': t('onboarding.quick.permFull'), 'full-access-shell': t('assistants.fullShell') };
  // Look v35 c S3-4: the recommendation is a tag beside the row's name, as other rows place a tag, not inside the segment.
  const options: [Mode, ReactNode][] = [
    ['ask', names.ask],
    ['accept-edits', names['accept-edits']],
    ['full-access', names['full-access']],
    ['full-access-shell', names['full-access-shell']],
  ];
  const value = MODES.includes(mode) ? (mode as Mode) : 'ask';
  const title = useChiefTitle(t);
  return (
    <div>
      <PageActions>
        <OpenBots t={t} />
      </PageActions>
      <PageSummary parts={[[t('approvals.sum.full'), full.on !== null && t(full.on ? 'approvals.sum.on' : 'approvals.sum.off')], [t('summary.mode'), modeRead && names[value]]]} />
      <ReachOffRow t={t} />
      <Sec label={t('approvals.full.section')}>
        <Row
          label={t('approvals.full.label')}
          desc={`${t(allowFull ? 'approvals.full.onDesc' : 'approvals.full.offDesc', { title })} ${t('approvals.full.home', { title })}`}
          // Back to on, the value a new install has.
          reset={full.on !== null && <Reset t={t} label={t('approvals.full.label')} show={!full.on} run={() => full.set(true)} />}
          extra={<ErrorLine t={t} error={full.error} retry={full.retry} className="err" />}
          // Drawn once the core answered, so the settings search focuses a live box.
          control={full.on !== null ? <Switch setting="allowFullAccess" label={t('approvals.full.label')} checked={full.on} onChange={full.set} /> : null}
        />
      </Sec>
      <MacApps core={core} t={t} sessions={sessions ?? []} />
      <Sec label={t('approvals.safety')}>
        <Row setting="mac-hold" label={t('approvals.hold.label')} desc={t('approvals.hold.desc')} control={<span className="chip tag">{t('approvals.hold.value')}</span>} />
        <PauseRow core={core} t={t} sessions={sessions ?? []} />
      </Sec>
      <Sec id="h-home-chief" title={t('approvals.chief.section', { title })}>
        <ErrorLine t={t} error={teamError} retry={loadTeam} className="err" />
        <Row label={t('bots.role.label')} desc={t('bots.role.desc')} control={<ChiefTitlePick t={t} titled />} />
        {/* Ticket 1034: the chief's job; with no chief yet, its set-up. The name is on the chief's Bot page. */}
        {lead ? (
          <Row
            label={t('team.job')}
            desc={lead.job.split('\n')[0]}
            control={
              <button type="button" className="btn" onClick={() => openBots(lead.id)}>
                {t('assistants.editJob')}
              </button>
            }
          />
        ) : !teamError ? (
          <Row
            label={t('assistants.noLead')}
            control={
              <button type="button" className="btn" onClick={() => (flushSync(() => closeSettings?.()), askNewBot('chief'))}>
                {t('assistants.setUp')}
              </button>
            }
          />
        ) : null}
        {!claude && <Row label={t('assistants.claudeOnly')} />}
        <Row
          label={t('assistants.mode')}
          chip={<span className="chip tag" data-recommended>{`${t('assistants.recommended')}: ${names.ask}`}</span>}
          reset={claude && <Reset t={t} label={t('assistants.mode')} show={value !== 'ask'} run={() => void setMode(null)} />}
          desc={
            <>
              {t('assistants.modeDesc', { title })} {t('assistants.applies')}
              {!allowFull && (
                <span className="warn" role="note">
                  {' '}
                  {t('mode.skipLocked')}
                </span>
              )}
              {value === 'full-access-shell' && (
                <span className="warn" role="note">
                  {' '}
                  {t('assistants.fullShellWarn')}
                </span>
              )}
              {error && <span role="alert"> {tipError(t, error)} {modeRetry && <WhyFix label={t('settings.kit.retry')} run={modeRetry} />}</span>}
            </>
          }
          control={
            <fieldset disabled={!claude} style={{ border: 0, margin: 0, padding: 0 }}>
              <Seg
                name="home-chief-mode"
                setting="homeChief"
                label={t('assistants.mode')}
                value={value}
                options={options}
                disabledOptions={!allowFull ? new Set<Mode>(['full-access', 'full-access-shell']) : undefined}
                onChange={(v) => void setMode(v === 'ask' ? null : v)}
              />
            </fieldset>
          }
        />
        <Row
          label={t('assistants.briefs')}
          desc={t('assistants.briefsDesc')}
          control={
            <button type="button" className="btn" onClick={() => (closeSettings?.(), openSchedules())}>
              {t('assistants.openSchedules')}
            </button>
          }
        />
        {/* A refusal stays when the value that was read again is off and hides the button. */}
        {(legacyConnectorsOff || legacyConnectorsErr) && (
          <Row
            setting="legacyHomeConnectors"
            label={t('assistants.legacyConnectors.label')}
            desc={
              <>
                {legacyConnectorsOff && t('assistants.legacyConnectors.desc')}
                {legacyConnectorsErr && <span role="alert"> {tipError(t, legacyConnectorsErr)} {legacyConnectorsRetry && <WhyFix label={t('settings.kit.retry')} run={legacyConnectorsRetry} />}</span>}
              </>
            }
            control={
              legacyConnectorsOff ? (
                <button type="button" className="btn" data-legacy-connectors-clear onClick={() => void setLegacyConnectorsOff(false)}>
                  {t('assistants.legacyConnectors.clear')}
                </button>
              ) : undefined
            }
          />
        )}
      </Sec>
    </div>
  );
}

const word = (key: 'settings.page.approvals' | 'settings.desc.approvals') => {
  const lang = document.documentElement.lang as keyof typeof TABLES;
  return TABLES[lang]?.[key] ?? TABLES.en[key] ?? 'Permissions & Approvals';
};
registerSettingsPage({
  id: PAGE,
  get title() {
    return word('settings.page.approvals');
  },
  get description() {
    return word('settings.desc.approvals');
  },
  group: 'agents',
  order: 5.5, // between Team (5) and Notes (6)
  fields: [
    { key: 'reachOff', at: '[data-setting="reachOffTurnOn"]' },
    { key: 'allowFullAccess', at: '[data-setting="allowFullAccess"]' },
    { key: 'pauseEverything', at: '[data-setting="pauseEverything"]' },
    { key: 'homeChief', at: '[data-setting="homeChief"]' },
    { key: 'macApps', at: '[data-setting="macApps"]' },
  ],
  render: (ctx) => <ApprovalsPage core={ctx.core} t={ctx.t} closeSettings={ctx.closeSettings} sessions={ctx.sessions} />,
});
