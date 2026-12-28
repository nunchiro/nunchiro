import type { AccountAgent } from './api';
import { errorNote, notePlain, rawError, type Note } from './errors';
import type { Key, T } from './i18n';
import { openExternal } from './sandbox/link';
import { INSTALL } from './settings/onboarding/state';

/** The note of a start that failed, for a session that has no card. A missing agent keeps the card's way to its install page. */
export function startNote(t: T, key: Key, e: unknown, session?: string): Note {
  const note = errorNote(t(key, { error: notePlain(t, e) }), e, session) as Exclude<Note, string>;
  const page = INSTALL[/^(claude|codex) --version: No such file/.exec(rawError(e))?.[1] as AccountAgent];
  return page ? { ...note, action: { label: t('problem.openInstall'), tip: page, run: () => void openExternal(page) } } : note;
}
