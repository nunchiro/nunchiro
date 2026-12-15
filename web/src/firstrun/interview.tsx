// An opt-in setup interview for a first window: once one agent is signed in, the Landing offers a short chat in which the
// agent asks a few questions and recommends. It starts a normal session in Home. It never blocks sign-in and changes no
// setting: the prompt tells the agent to recommend only, and the offer never comes back after Skip or Start.
import { useEffect, useState } from 'react';
import type { AccountAgent, Account, CoreClient } from '../api';
import { firstPrompt, gated } from '../chat/landing';
import { holdText } from '../chat/held';
import { setDraft } from '../composer-drafts';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import { quickStart } from '../NewSession';
import { checkOnOpen, useOwnChecks, withOwnChecks } from '../settings/accounts/ownCheck';
import type { Session } from '../types';
import { everStarted } from './ever';

/** Sent as the interview's first message. It states the owner's boundary in the agent's own words: recommend, never change. */
export const INTERVIEW_PROMPT = `Help me set up Nunchiro. Interview me: ask 4 or 5 short questions, one at a time, and wait for my answer before the next one. Reply in the language I write in.
1. What I mainly use Nunchiro for: a coding workspace, or also everyday bots and routines.
2. The main project folder or folders I work in.
3. How I want approvals to work: ask before edits, or accept edits automatically.
4. Which optional features I care about: starter bot templates, linking a second Mac, macOS Hands.
When I have answered, give me a short list of recommendations. You only recommend. Never change permissions, approvals, settings.json or playbook.toml, and edit no file for this. For each choice that is mine to make, name the page: Settings > Projects for folders, Settings > Permissions & Approvals for approvals, Settings > Machines for a second Mac, Settings > macOS permissions for Hands. For bots, name the starter bot templates that fit and tell me to press Install on its card in Bots. One card installs one bot.`;

// 'open' is written the first time a window that never ran before loads this file, so a reload keeps the offer; 'done' is
// Skip or Start. A window that has launched before (everStarted) is never offered it.
const KEY = 'nunchiro.firstrun.interview';
const FIRST_WINDOW = !everStarted();
const read = () => {
  try {
    return localStorage.getItem(KEY);
  } catch {
    return null;
  }
};
const write = (v: 'open' | 'done') => {
  try {
    localStorage.setItem(KEY, v);
  } catch {
    // Blocked storage: the offer shows again after a reload.
  }
};
if (FIRST_WINDOW && read() === null) write('open');
const wanted = () => read() === 'open' || (read() === null && FIRST_WINDOW);

const ORDER: AccountAgent[] = ['claude', 'codex'];

/** What the offer needs from the window. `home` is Home's folder: no project has to exist yet. */
export type Interview = { core: CoreClient; connected: boolean; sessions: Session[]; home: string; open: (id: string) => void };

/** The first signed-in agent, when the offer is still wanted and no session exists; else null. Reads the window's own
 *  sign-in checks (the ones Settings > Onboarding made) and the added accounts. */
export function useInterviewOffer({ core, connected, sessions, home, open }: Interview) {
  const [on, setOn] = useState(wanted);
  const [listed, setListed] = useState<Account[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const checks = useOwnChecks();
  const look = on && connected && sessions.length === 0;
  useEffect(() => {
    if (!look) return;
    let live = true;
    // Sign-in happens outside the window, so everything is read again when the user comes back.
    const read = () => {
      core.firstRun().then((r) => checkOnOpen(core, r.agents.filter((a) => a.found).map((a) => a.agent)), () => {});
      core.accounts(true).then((r) => live && setListed(r.accounts), () => {});
    };
    read();
    window.addEventListener('focus', read);
    return () => {
      live = false;
      window.removeEventListener('focus', read);
    };
  }, [core, look]);
  const agent = look ? ORDER.find((a) => withOwnChecks(listed, checks).some((x) => x.agent === a && x.signed_in === 'yes')) : undefined;
  if (!agent || !home) return null;
  const finish = () => (write('done'), setOn(false));
  const start = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      // `wait`: a start held for low memory waits and goes by itself, as every other start does.
      const s = await quickStart(core, sessions, null, agent, home, false, true);
      if (!s) throw new Error('not started');
      finish();
      try {
        await firstPrompt(core, s, INTERVIEW_PROMPT);
      } catch (e) {
        // A screen not settled yet (a trust question) holds the words; any other refusal puts them in the session's box.
        if (gated(e)) holdText(s.id, INTERVIEW_PROMPT);
        else setDraft(s.id, INTERVIEW_PROMPT);
      }
      open(s.id);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  };
  return { start, skip: finish, busy, error };
}

export type Offer = NonNullable<ReturnType<typeof useInterviewOffer>>;

export function InterviewOffer({ t, offer }: { t: T; offer: Offer }) {
  return (
    <div className="landing-setup" role="group" aria-label={t('firstrun.interview.group')}>
      <button className="btn p" disabled={offer.busy} onClick={offer.start}>
        {t('firstrun.interview.start')}
      </button>
      <p className="landing-setup-hint">{t('firstrun.interview.hint')}</p>
      <button className="btn" disabled={offer.busy} onClick={offer.skip}>
        {t('firstrun.interview.skip')}
      </button>
      {!!offer.error && <ErrorLine t={t} error={offer.error} />}
    </div>
  );
}
