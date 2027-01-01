import type { CoreClient } from '../api';
import { eyesOf, openBots } from '../bots/bots';
import { Face } from '../bots/Face';
import type { T } from '../i18n';
import { useLeadName } from '../tree/leadName';
import { Row, Sec } from '../settings/shell/Row';
import type { Session } from '../types';
import { coordinatorOf } from './coordinator';
import { leadOf, useTeam } from './lead';
import { RuleText, useLevels } from './level';
import { useTasks } from './tasks';

/** The project page's Lead: who leads `place` now, with which model and how many open tasks, and the way to Bots, where a
 *  Lead is edited. */
export function LeadCard({ core, t, project, place, sessions }: { core: CoreClient; t: T; project: string; place: string; sessions: Session[] }) {
  const team = useTeam(core, true);
  const { table } = useLevels(core);
  const { tasks, place: read } = useTasks(core, project, true, sessions); // null until a read worked
  const mate = leadOf(team, project);
  const chosen = team.coordinators?.[project] ? coordinatorOf(team, sessions, project) : null;
  const bot = chosen ? undefined : team.bots?.find((b) => b.id === mate?.id);
  const open = tasks.filter((x) => !x.closed).length;
  const name = useLeadName(chosen ?? undefined) || mate?.name;
  return (
    <Sec
      id="h-pj-lead"
      title={t('lead.coord.badge')}
      action={
        <button type="button" className="btn" onClick={() => openBots(mate?.id)}>
          {t('bots.open')}
        </button>
      }
    >
      <Row
        setting="projects.lead"
        icon={bot && <Face t={t} face={bot.face} name={bot.name} eyes={eyesOf(sessions, bot.id)} size={34} botId={bot.id} sidecar={team.faces?.[bot.id]} />}
        label={name ?? t('lead.rules.noLead')}
        chip={name && <span className="pj-chip">{place}</span>}
        desc={
          name && (
            <>
              {chosen ? t('lead.coord.from') : mate && <><b><RuleText t={t} table={table} m={mate} own /></b> {t('lead.rules.modelNext')}</>}
              {read && <> · {t(open === 1 ? 'lead.rules.tasksNow.one' : 'lead.rules.tasksNow.other', { n: open })}</>}
            </>
          )
        }
      />
    </Sec>
  );
}
