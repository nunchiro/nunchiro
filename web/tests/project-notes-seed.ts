// Project notes on the socket (project-notes-f5.spec.ts, and the themes sweep): the core's notes, the session's turnover
// and design-first state and its owner cards are stood in for, and the window's notes and answer requests are counted.
import type { Page } from '@playwright/test';
import type { Decision, Session } from '../src/types';

const NOTES = (place: string) => ({
  place,
  started: 'started 2026-11-29 at the first handover',
  updated: Date.now() - 9 * 60_000,
  decisions: [
    { date: '2026-11-29', text: 'Search matches row words only', source: 'you, in Settings search', quote: 'search should match the words of each row only', state: 'core' },
    { date: '2026-11-29', text: 'Esc clears the box first, then closes', source: '', state: 'changed' },
    { date: '2026-11-30', text: 'Ship it without review', source: '', state: 'file' },
    { date: '2026-11-30', text: 'Keyboard first', source: 'your card', state: 'removed' },
  ],
  roadmap: [
    { n: '1', title: 'Search box and index', status: 'judge passed 11-29', state: 'done' },
    { n: '2', title: 'Keyboard and languages', status: '5 of 7 languages', state: 'run' },
    { n: '3', title: 'Search across all settings pages', status: 'not started', state: 'idle' },
  ],
  progress: [
    { at: '2026-11-30 05:58', text: 'Handover 2 · note finished after the check asked · 2 tasks carried over', who: 'coordinator', state: 'core' },
    { at: '2026-11-30 03:40', text: '5 of 7 translations merged into the working branch', who: 'coordinator', state: 'core' },
    { at: '2026-11-30 01:12', text: 'Handover 1 · checked · Keyboard map merged', who: 'coordinator', state: 'core' },
  ],
});

/** Notes the first handover started, with nothing in them yet (the cards' empty lines). */
export const EMPTY = (place: string) => ({ ...NOTES(place), decisions: [], roadmap: [], progress: [] });

export async function fake(page: Page, project: string, patch: Partial<Session>, owner: (id: string) => Decision[] = () => [], off = false, notes: (place: string) => object = NOTES) {
  const asked: string[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const r = typeof m === 'string' ? JSON.parse(m) : null;
      if (r?.request?.op === 'team_list') return ws.send(JSON.stringify({ id: r.id, response: { Ok: { type: 'team', teammates: [{ id: 'lead-p', name: 'Settings search', job: 'lead', kind: 'claude', project, lead: true }], bots: [], home: '' } } }));
      if (r?.request?.op === 'notes_read') return ws.send(JSON.stringify({ id: r.id, response: { Ok: { type: 'project_notes', notes: !off && r.request.projects.includes(project) ? [notes(project)] : [], off: off ? [project] : [] } } }));
      if (r?.request?.op === 'notes') {
        asked.push(`${r.request.what}${r.request.session ? ' ' + r.request.session : ''}`);
        return ws.send(JSON.stringify({ id: r.id, response: { Ok: { type: 'ack' } } }));
      }
      if (r?.request?.op === 'answer') {
        asked.push(`answer ${JSON.stringify(r.request.answer)}`);
        return ws.send(JSON.stringify({ id: r.id, response: { Ok: { type: 'ack' } } }));
      }
      server.send(m);
    });
    server.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (frame?.event === 'snapshot') {
        const sessions = (frame.sessions as Session[]).map((s) => (s.project === project ? { ...s, teammate: 'lead-p', ...patch } : s));
        const mine = sessions.find((s) => s.project === project);
        ws.send(JSON.stringify({ ...frame, sessions, owner_decisions: [...(frame.owner_decisions ?? []), ...(mine ? owner(mine.id) : [])] }));
      } else ws.send(m);
    });
  });
  return asked;
}
