// Tickets 1034 and SET-PARITY-01: the Home chief of staff's name, changed at the head of its Bot page. `saveAssistant` is
// also the onboarding step's save.
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, rawError } from '../errors';
import { draftOf, saveOp } from '../features/team';
import type { T } from '../i18n';
import { setTeam as shareTeam, type Team, type Teammate } from '../lead/lead';
import { PLAIN } from '../plainText';

/** Ticket 1034: names the Home lead through `team_save`, which starts nothing. With no Home lead yet it adds one (a
 *  Claude seat, the default job, leading Home); with one it changes only the name. The tree and the headers follow at once. */
export async function saveAssistant(core: CoreClient, t: T, name: string, lead: Teammate | null) {
  const list = (await core.request(saveOp(lead ? { ...draftOf(lead), name } : { name, job: t('assistants.defaultJob'), kind: 'claude', project: '', model: '', effort: '', lead: true }))) as Team;
  shareTeam(list);
  return list;
}

/** The name as a field: Enter or leaving it saves; Esc, an empty field or a refused name puts the saved name back. */
export function ChiefName({ core, t, lead }: { core: CoreClient; t: T; lead: Teammate }) {
  const [name, setName] = useState(lead.name);
  const [error, setError] = useState<unknown>('');
  useEffect(() => setName(lead.name), [lead.name]);
  const commit = () => {
    const next = name.trim();
    if (!next || next === lead.name) return setName(lead.name);
    setError('');
    void saveAssistant(core, t, next, lead).catch((e) => (setError(e), setName(lead.name)));
  };
  return (
    <>
      <input
        {...PLAIN}
        className="sinp bot-rename"
        data-assistant-name
        aria-label={t('team.name')}
        value={name}
        maxLength={40}
        onChange={(e) => setName(e.target.value)}
        onBlur={commit}
        // Esc with a changed name only puts it back; the overlay's own Esc waits for the next press.
        onKeyDown={(e) => (e.key === 'Enter' ? e.currentTarget.blur() : e.key === 'Escape' && name !== lead.name && (e.stopPropagation(), setName(lead.name)))}
      />
      <ErrorLine t={t} error={error ? rawError(error) : ''} className="conflict errline" />
    </>
  );
}
