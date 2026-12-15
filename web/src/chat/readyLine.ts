// Pure helper formatting the static "ready to chat" summary line from core's frozen `Session.children` counts.
import type { T } from '../i18n';
import type { Session } from '../types';

/** One-line ready summary for a session at rest with active descendants (`attention.waiting_for_children`).
 *  Every part comes from `Session.children`, so their sum matches the sidebar pill (`childTotal`). */
export function readyLine(t: T, s: Pick<Session, 'children'>, lead: boolean): string {
  const parts: string[] = [t(lead ? 'mw.ready.lead' : 'mw.ready.self')];
  const c = s.children;
  if (c) {
    if (c.running > 0) {
      const key = lead
        ? c.running === 1
          ? 'mw.ready.worker.one'
          : 'mw.ready.worker.other'
        : c.running === 1
          ? 'mw.ready.agent.one'
          : 'mw.ready.agent.other';
      parts.push(t(key, { n: c.running }));
    }
    if (c.needs_you > 0) {
      parts.push(t(c.needs_you === 1 ? 'mw.ready.needs.one' : 'mw.ready.needs.other', { n: c.needs_you }));
    }
    if (c.failed > 0) {
      parts.push(t('mw.ready.failed', { n: c.failed }));
    }
  }
  return parts.join(' · ');
}
