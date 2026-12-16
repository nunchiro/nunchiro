// Pure helper formatting the static "ready to chat" summary line from core's frozen `Session.children` counts.
import type { T } from '../i18n';
import type { Session } from '../types';

/** One part of the ready line; `need`: the part that waits for the user. */
export type ReadyPart = { text: string; need?: boolean };

/** The ready summary of a session at rest with active descendants (`attention.waiting_for_children`), part by part.
 *  Every part comes from `Session.children`, so their sum matches the sidebar pill (`childTotal`). */
export function readyParts(t: T, s: Pick<Session, 'children'>, lead: boolean): ReadyPart[] {
  const parts: ReadyPart[] = [{ text: t(lead ? 'mw.ready.lead' : 'mw.ready.self') }];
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
      parts.push({ text: t(key, { n: c.running }) });
    }
    if (c.needs_you > 0) {
      parts.push({ text: t(c.needs_you === 1 ? 'mw.ready.needs.one' : 'mw.ready.needs.other', { n: c.needs_you }), need: true });
    }
    if (c.failed > 0) {
      parts.push({ text: t('mw.ready.failed', { n: c.failed }) });
    }
  }
  return parts;
}

/** The same summary as one line. */
export const readyLine = (t: T, s: Pick<Session, 'children'>, lead: boolean): string =>
  readyParts(t, s, lead)
    .map((p) => p.text)
    .join(' · ');
