import type { CoreClient } from '../api';
import { openBots } from '../bots/bots';
import type { T } from '../i18n';
import { sessionName } from '../sessionNames';
import { Row, Sec } from '../settings/shell/Row';
import type { Session } from '../types';
import { coordinatorOf } from './coordinator';
import { leadOf, useTeam } from './lead';

/** The project page's Lead: who leads it now, and the way to Bots, where a Lead is edited. */
export function LeadCard({ core, t, project, sessions }: { core: CoreClient; t: T; project: string; sessions: Session[] }) {
  const team = useTeam(core, true);
  const mate = leadOf(team, project);
  const chosen = team.coordinators?.[project] ? coordinatorOf(team, sessions, project) : null;
  return (
    <Sec id="h-pj-lead" title={t('lead.coord.badge')}>
      <Row
        setting="projects.lead"
        label={(chosen ? sessionName(chosen) : mate?.name) ?? t('lead.rules.noLead')}
        desc={chosen ? t('lead.coord.from') : undefined}
        control={
          <button type="button" className="btn" onClick={() => openBots(mate?.id)}>
            {t('bots.open')}
          </button>
        }
      />
    </Sec>
  );
}
